//go:build cgo && windows

package wem

/*
#cgo CFLAGS: -I${SRCDIR}/../../../../sound2wem/ffmpeg-master-latest-win64-gpl-shared/include
#cgo LDFLAGS: -L${SRCDIR}/../../../../sound2wem/ffmpeg-master-latest-win64-gpl-shared/lib -lavformat -lavcodec -lswresample -lavutil

#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/opt.h>
#include <libavutil/channel_layout.h>
#include <libavutil/mathematics.h>
#include <libswresample/swresample.h>
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    const uint8_t *data;
    int size;
    int pos;
} MemReader;

static int mem_read(void *opaque, uint8_t *buf, int buf_size) {
    MemReader *r = (MemReader *)opaque;
    int rem = r->size - r->pos;
    if (rem <= 0) return AVERROR_EOF;
    if (buf_size > rem) buf_size = rem;
    memcpy(buf, r->data + r->pos, (size_t)buf_size);
    r->pos += buf_size;
    return buf_size;
}

static int64_t mem_seek(void *opaque, int64_t offset, int whence) {
    MemReader *r = (MemReader *)opaque;
    if (whence == AVSEEK_SIZE) return r->size;
    int64_t target = 0;
    if (whence == SEEK_SET) target = offset;
    else if (whence == SEEK_CUR) target = r->pos + offset;
    else if (whence == SEEK_END) target = r->size + offset;
    else return -1;
    if (target < 0 || target > r->size) return -1;
    r->pos = (int)target;
    return target;
}

typedef struct {
    uint8_t *data;
    size_t len;
    size_t cap;
} ByteBuf;

typedef struct {
    uint32_t *sizes;
    size_t count;
    size_t cap;
} SizeVec;

static int buf_append(ByteBuf *b, const uint8_t *src, size_t n) {
    if (b->len + n > b->cap) {
        size_t ncap = b->cap ? b->cap * 2 : 4096;
        while (ncap < b->len + n) ncap *= 2;
        uint8_t *nd = (uint8_t *)realloc(b->data, ncap);
        if (!nd) return -1;
        b->data = nd;
        b->cap = ncap;
    }
    memcpy(b->data + b->len, src, n);
    b->len += n;
    return 0;
}

static int vec_push(SizeVec *v, uint32_t sz) {
    if (v->count >= v->cap) {
        size_t ncap = v->cap ? v->cap * 2 : 64;
        uint32_t *ns = (uint32_t *)realloc(v->sizes, ncap * sizeof(uint32_t));
        if (!ns) return -1;
        v->sizes = ns;
        v->cap = ncap;
    }
    v->sizes[v->count++] = sz;
    return 0;
}

typedef struct {
    uint8_t *pkt_data;
    size_t pkt_data_len;
    uint32_t *pkt_sizes;
    size_t pkt_count;
    uint16_t pre_skip;
    uint64_t total_samples;
    int err;
} EncodeResult;

static void free_result(EncodeResult *res) {
    free(res->pkt_data);
    free(res->pkt_sizes);
    res->pkt_data = NULL;
    res->pkt_sizes = NULL;
}

static int drain_encoder(AVCodecContext *enc, AVPacket *pkt, ByteBuf *data, SizeVec *sizes) {
    int ret;
    while ((ret = avcodec_receive_packet(enc, pkt)) == 0) {
        if (pkt->size > 0) {
            if (buf_append(data, pkt->data, (size_t)pkt->size) != 0 ||
                vec_push(sizes, (uint32_t)pkt->size) != 0) {
                av_packet_unref(pkt);
                return AVERROR(ENOMEM);
            }
        }
        av_packet_unref(pkt);
    }
    if (ret == AVERROR(EAGAIN) || ret == AVERROR_EOF) return 0;
    return ret;
}

static EncodeResult encode_internal(AVFormatContext *fmt, int64_t bitrate, float gain_lin, int complexity) {
    av_log_set_level(AV_LOG_ERROR);
    EncodeResult res;
    memset(&res, 0, sizeof(res));

    AVCodecContext *dec = NULL;
    AVCodecContext *enc = NULL;
    SwrContext *swr = NULL;
    AVFrame *decFrame = NULL;
    AVFrame *encFrame = NULL;
    AVPacket *inPkt = NULL;
    AVPacket *outPkt = NULL;
    ByteBuf data = {0};
    SizeVec sizes = {0};
    float *fifo = NULL;
    int fifo_len = 0;
    int fifo_cap = 0;
    int64_t total_in = 0;
    int64_t next_pts = 0;

    int ret = avformat_find_stream_info(fmt, NULL);
    if (ret < 0) { res.err = ret; goto cleanup; }

    const AVCodec *decCodec = NULL;
    int streamIdx = av_find_best_stream(fmt, AVMEDIA_TYPE_AUDIO, -1, -1, &decCodec, 0);
    if (streamIdx < 0) { res.err = streamIdx; goto cleanup; }

    AVStream *st = fmt->streams[streamIdx];
    dec = avcodec_alloc_context3(decCodec);
    if (!dec) { res.err = AVERROR(ENOMEM); goto cleanup; }
    if ((ret = avcodec_parameters_to_context(dec, st->codecpar)) < 0) { res.err = ret; goto cleanup; }
    if ((ret = avcodec_open2(dec, decCodec, NULL)) < 0) { res.err = ret; goto cleanup; }

    const AVCodec *encCodec = avcodec_find_encoder_by_name("libopus");
    if (!encCodec) { res.err = AVERROR_ENCODER_NOT_FOUND; goto cleanup; }
    enc = avcodec_alloc_context3(encCodec);
    if (!enc) { res.err = AVERROR(ENOMEM); goto cleanup; }

    AVChannelLayout mono = AV_CHANNEL_LAYOUT_MONO;
    av_channel_layout_copy(&enc->ch_layout, &mono);
    enc->sample_rate = 48000;
    enc->sample_fmt = AV_SAMPLE_FMT_FLT;
    enc->bit_rate = bitrate;
    enc->time_base = (AVRational){1, 48000};
    av_opt_set(enc->priv_data, "vbr", "on", 0);
    av_opt_set(enc->priv_data, "application", "audio", 0);
    av_opt_set_double(enc->priv_data, "frame_duration", 20.0, 0);
    if (complexity >= 0 && complexity <= 10) {
        enc->compression_level = complexity;
    }

    if ((ret = avcodec_open2(enc, encCodec, NULL)) < 0) { res.err = ret; goto cleanup; }
    res.pre_skip = (uint16_t)enc->initial_padding;

    AVChannelLayout inLayout;
    if (dec->ch_layout.nb_channels > 0) {
        av_channel_layout_copy(&inLayout, &dec->ch_layout);
    } else {
        av_channel_layout_default(&inLayout, 1);
    }
    ret = swr_alloc_set_opts2(&swr, &mono, AV_SAMPLE_FMT_FLT, 48000,
                              &inLayout, dec->sample_fmt, dec->sample_rate, 0, NULL);
    av_channel_layout_uninit(&inLayout);
    if (ret < 0) { res.err = ret; goto cleanup; }
    if ((ret = swr_init(swr)) < 0) { res.err = ret; goto cleanup; }

    decFrame = av_frame_alloc();
    encFrame = av_frame_alloc();
    inPkt = av_packet_alloc();
    outPkt = av_packet_alloc();
    if (!decFrame || !encFrame || !inPkt || !outPkt) { res.err = AVERROR(ENOMEM); goto cleanup; }

    encFrame->format = AV_SAMPLE_FMT_FLT;
    encFrame->sample_rate = 48000;
    av_channel_layout_copy(&encFrame->ch_layout, &mono);
    encFrame->nb_samples = 960;
    if ((ret = av_frame_get_buffer(encFrame, 0)) < 0) { res.err = ret; goto cleanup; }

    fifo_cap = 16384;
    fifo = (float *)malloc((size_t)fifo_cap * sizeof(float));
    if (!fifo) { res.err = AVERROR(ENOMEM); goto cleanup; }

    int frame_size = enc->frame_size > 0 ? enc->frame_size : 960;

    // Decode loop
    int eof = 0;
    while (!eof) {
        ret = av_read_frame(fmt, inPkt);
        if (ret == AVERROR_EOF) {
            eof = 1;
            avcodec_send_packet(dec, NULL);
        } else if (ret < 0) {
            res.err = ret;
            goto cleanup;
        } else {
            if (inPkt->stream_index != streamIdx) {
                av_packet_unref(inPkt);
                continue;
            }
            ret = avcodec_send_packet(dec, inPkt);
            av_packet_unref(inPkt);
            if (ret < 0 && ret != AVERROR(EAGAIN)) {
                res.err = ret;
                goto cleanup;
            }
        }

        while ((ret = avcodec_receive_frame(dec, decFrame)) == 0) {
            int out_max = swr_get_out_samples(swr, decFrame->nb_samples);
            if (out_max < 0) { res.err = out_max; goto cleanup; }
            if (fifo_len + out_max > fifo_cap) {
                int ncap = fifo_cap * 2;
                while (ncap < fifo_len + out_max) ncap *= 2;
                float *nf = (float *)realloc(fifo, (size_t)ncap * sizeof(float));
                if (!nf) { res.err = AVERROR(ENOMEM); goto cleanup; }
                fifo = nf;
                fifo_cap = ncap;
            }
            uint8_t *out_ptr = (uint8_t *)(fifo + fifo_len);
            int conv = swr_convert(swr, &out_ptr, out_max,
                                   (const uint8_t **)decFrame->extended_data, decFrame->nb_samples);
            if (conv < 0) { res.err = conv; goto cleanup; }
            if (gain_lin != 1.0f) {
                for (int i = 0; i < conv; i++) {
                    float v = fifo[fifo_len + i] * gain_lin;
                    if (v > 1.0f) v = 1.0f;
                    else if (v < -1.0f) v = -1.0f;
                    fifo[fifo_len + i] = v;
                }
            }
            fifo_len += conv;
            total_in += conv;
            av_frame_unref(decFrame);

            while (fifo_len >= frame_size) {
                if ((ret = av_frame_make_writable(encFrame)) < 0) { res.err = ret; goto cleanup; }
                encFrame->nb_samples = frame_size;
                encFrame->pts = next_pts;
                next_pts += frame_size;
                memcpy(encFrame->data[0], fifo, (size_t)frame_size * sizeof(float));
                fifo_len -= frame_size;
                if (fifo_len > 0) {
                    memmove(fifo, fifo + frame_size, (size_t)fifo_len * sizeof(float));
                }
                if ((ret = avcodec_send_frame(enc, encFrame)) < 0) { res.err = ret; goto cleanup; }
                if ((ret = drain_encoder(enc, outPkt, &data, &sizes)) < 0) { res.err = ret; goto cleanup; }
            }
        }
        if (ret != AVERROR(EAGAIN) && ret != AVERROR_EOF) {
            res.err = ret;
            goto cleanup;
        }
    }

    // Flush resampler
    for (;;) {
        int out_max = swr_get_out_samples(swr, 0);
        if (out_max <= 0) break;
        if (fifo_len + out_max > fifo_cap) {
            int ncap = fifo_cap * 2;
            while (ncap < fifo_len + out_max) ncap *= 2;
            float *nf = (float *)realloc(fifo, (size_t)ncap * sizeof(float));
            if (!nf) { res.err = AVERROR(ENOMEM); goto cleanup; }
            fifo = nf;
            fifo_cap = ncap;
        }
        uint8_t *out_ptr = (uint8_t *)(fifo + fifo_len);
        int conv = swr_convert(swr, &out_ptr, out_max, NULL, 0);
        if (conv <= 0) break;
        if (gain_lin != 1.0f) {
            for (int i = 0; i < conv; i++) {
                float v = fifo[fifo_len + i] * gain_lin;
                if (v > 1.0f) v = 1.0f;
                else if (v < -1.0f) v = -1.0f;
                fifo[fifo_len + i] = v;
            }
        }
        fifo_len += conv;
        total_in += conv;
    }

    // Send remaining full frames, then final partial frame (zero-padded to frame_size)
    while (fifo_len > 0) {
        if ((ret = av_frame_make_writable(encFrame)) < 0) { res.err = ret; goto cleanup; }
        int take = fifo_len >= frame_size ? frame_size : fifo_len;
        encFrame->nb_samples = frame_size;
        encFrame->pts = next_pts;
        next_pts += frame_size;
        memcpy(encFrame->data[0], fifo, (size_t)take * sizeof(float));
        if (take < frame_size) {
            memset(((float *)encFrame->data[0]) + take, 0, (size_t)(frame_size - take) * sizeof(float));
        }
        fifo_len -= take;
        if (fifo_len > 0) {
            memmove(fifo, fifo + take, (size_t)fifo_len * sizeof(float));
        }
        if ((ret = avcodec_send_frame(enc, encFrame)) < 0) { res.err = ret; goto cleanup; }
        if ((ret = drain_encoder(enc, outPkt, &data, &sizes)) < 0) { res.err = ret; goto cleanup; }
    }

    // Flush encoder
    if ((ret = avcodec_send_frame(enc, NULL)) < 0) { res.err = ret; goto cleanup; }
    if ((ret = drain_encoder(enc, outPkt, &data, &sizes)) < 0) { res.err = ret; goto cleanup; }

    res.pkt_data = data.data;
    res.pkt_data_len = data.len;
    res.pkt_sizes = sizes.sizes;
    res.pkt_count = sizes.count;
    res.total_samples = (uint64_t)total_in;
    data.data = NULL;
    sizes.sizes = NULL;

cleanup:
    free(fifo);
    free(data.data);
    free(sizes.sizes);
    av_packet_free(&outPkt);
    av_packet_free(&inPkt);
    av_frame_free(&encFrame);
    av_frame_free(&decFrame);
    swr_free(&swr);
    avcodec_free_context(&enc);
    avcodec_free_context(&dec);
    return res;
}

static EncodeResult encode_bytes_libav(const uint8_t *buf, int len, int64_t bitrate, float gain_lin, int complexity) {
    EncodeResult res;
    memset(&res, 0, sizeof(res));

    MemReader reader = { buf, len, 0 };
    uint8_t *avio_buf = (uint8_t *)av_malloc(32768);
    if (!avio_buf) { res.err = AVERROR(ENOMEM); return res; }

    AVIOContext *avio = avio_alloc_context(avio_buf, 32768, 0, &reader, mem_read, NULL, mem_seek);
    if (!avio) { av_free(avio_buf); res.err = AVERROR(ENOMEM); return res; }

    AVFormatContext *fmt = avformat_alloc_context();
    if (!fmt) {
        av_freep(&avio->buffer);
        avio_context_free(&avio);
        res.err = AVERROR(ENOMEM);
        return res;
    }
    fmt->pb = avio;
    fmt->flags |= AVFMT_FLAG_CUSTOM_IO;

    int ret = avformat_open_input(&fmt, NULL, NULL, NULL);
    if (ret < 0) {
        if (fmt) avformat_free_context(fmt);
        av_freep(&avio->buffer);
        avio_context_free(&avio);
        res.err = ret;
        return res;
    }

    res = encode_internal(fmt, bitrate, gain_lin, complexity);
    avformat_close_input(&fmt);
    av_freep(&avio->buffer);
    avio_context_free(&avio);
    return res;
}

static EncodeResult encode_file_libav(const char *path, int64_t bitrate, float gain_lin, int complexity) {
    EncodeResult res;
    memset(&res, 0, sizeof(res));

    AVFormatContext *fmt = NULL;
    int ret = avformat_open_input(&fmt, path, NULL, NULL);
    if (ret < 0) {
        res.err = ret;
        return res;
    }
    res = encode_internal(fmt, bitrate, gain_lin, complexity);
    avformat_close_input(&fmt);
    return res;
}

// Reusable per-worker scratch state (frames, packets, FIFO, output buffers, avio buffer).
// Note: AVCodecContext (libopus) is recreated per file because FFmpeg's libopus wrapper
// does not support avcodec_flush_buffers() after EOF draining.
typedef struct {
    AVFrame *decFrame;
    AVFrame *encFrame;
    AVPacket *inPkt;
    AVPacket *outPkt;
    float *fifo;
    int fifo_cap;
    ByteBuf data;
    SizeVec sizes;
    uint8_t *avio_buf;
    int64_t bitrate;
    float gain_lin;
    int complexity;
} LibavSessionCtx;

static LibavSessionCtx *session_open(int64_t bitrate, float gain_lin, int complexity) {
    av_log_set_level(AV_LOG_ERROR);
    LibavSessionCtx *s = (LibavSessionCtx *)calloc(1, sizeof(LibavSessionCtx));
    if (!s) return NULL;
    s->bitrate = bitrate;
    s->gain_lin = gain_lin;
    s->complexity = complexity;

    s->decFrame = av_frame_alloc();
    s->encFrame = av_frame_alloc();
    s->inPkt = av_packet_alloc();
    s->outPkt = av_packet_alloc();
    s->fifo_cap = 16384;
    s->fifo = (float *)malloc((size_t)s->fifo_cap * sizeof(float));
    s->avio_buf = (uint8_t *)av_malloc(32768);
    if (!s->decFrame || !s->encFrame || !s->inPkt || !s->outPkt || !s->fifo || !s->avio_buf) {
        free(s->fifo);
        av_free(s->avio_buf);
        av_packet_free(&s->outPkt);
        av_packet_free(&s->inPkt);
        av_frame_free(&s->encFrame);
        av_frame_free(&s->decFrame);
        free(s);
        return NULL;
    }

    AVChannelLayout mono = AV_CHANNEL_LAYOUT_MONO;
    s->encFrame->format = AV_SAMPLE_FMT_FLT;
    s->encFrame->sample_rate = 48000;
    av_channel_layout_copy(&s->encFrame->ch_layout, &mono);
    s->encFrame->nb_samples = 960;
    if (av_frame_get_buffer(s->encFrame, 0) < 0) {
        free(s->fifo);
        av_free(s->avio_buf);
        av_packet_free(&s->outPkt);
        av_packet_free(&s->inPkt);
        av_frame_free(&s->encFrame);
        av_frame_free(&s->decFrame);
        free(s);
        return NULL;
    }
    return s;
}

static void session_close(LibavSessionCtx *s) {
    if (!s) return;
    free(s->fifo);
    free(s->data.data);
    free(s->sizes.sizes);
    av_free(s->avio_buf);
    av_packet_free(&s->outPkt);
    av_packet_free(&s->inPkt);
    av_frame_free(&s->encFrame);
    av_frame_free(&s->decFrame);
    free(s);
}

static EncodeResult session_encode_bytes(LibavSessionCtx *s, const uint8_t *buf, int len) {
    EncodeResult res;
    memset(&res, 0, sizeof(res));

    s->data.len = 0;
    s->sizes.count = 0;

    MemReader reader = { buf, len, 0 };
    // Reuse avio_buf by handing it to avio_alloc_context and taking it back before avio_context_free.
    AVIOContext *avio = avio_alloc_context(s->avio_buf, 32768, 0, &reader, mem_read, NULL, mem_seek);
    if (!avio) { res.err = AVERROR(ENOMEM); return res; }

    AVFormatContext *fmt = avformat_alloc_context();
    if (!fmt) {
        s->avio_buf = avio->buffer;
        avio->buffer = NULL;
        avio_context_free(&avio);
        res.err = AVERROR(ENOMEM);
        return res;
    }
    fmt->pb = avio;
    fmt->flags |= AVFMT_FLAG_CUSTOM_IO;

    int ret = avformat_open_input(&fmt, NULL, NULL, NULL);
    if (ret < 0) {
        if (fmt) avformat_free_context(fmt);
        s->avio_buf = avio->buffer;
        avio->buffer = NULL;
        avio_context_free(&avio);
        res.err = ret;
        return res;
    }

    AVCodecContext *dec = NULL;
    AVCodecContext *enc = NULL;
    SwrContext *swr = NULL;
    int fifo_len = 0;
    int64_t total_in = 0;
    int64_t next_pts = 0;
    AVChannelLayout mono = AV_CHANNEL_LAYOUT_MONO;

    if ((ret = avformat_find_stream_info(fmt, NULL)) < 0) { res.err = ret; goto cleanup; }
    const AVCodec *decCodec = NULL;
    int streamIdx = av_find_best_stream(fmt, AVMEDIA_TYPE_AUDIO, -1, -1, &decCodec, 0);
    if (streamIdx < 0) { res.err = streamIdx; goto cleanup; }

    AVStream *st = fmt->streams[streamIdx];
    dec = avcodec_alloc_context3(decCodec);
    if (!dec) { res.err = AVERROR(ENOMEM); goto cleanup; }
    if ((ret = avcodec_parameters_to_context(dec, st->codecpar)) < 0) { res.err = ret; goto cleanup; }
    if ((ret = avcodec_open2(dec, decCodec, NULL)) < 0) { res.err = ret; goto cleanup; }

    const AVCodec *encCodec = avcodec_find_encoder_by_name("libopus");
    if (!encCodec) { res.err = AVERROR_ENCODER_NOT_FOUND; goto cleanup; }
    enc = avcodec_alloc_context3(encCodec);
    if (!enc) { res.err = AVERROR(ENOMEM); goto cleanup; }

    av_channel_layout_copy(&enc->ch_layout, &mono);
    enc->sample_rate = 48000;
    enc->sample_fmt = AV_SAMPLE_FMT_FLT;
    enc->bit_rate = s->bitrate;
    enc->time_base = (AVRational){1, 48000};
    av_opt_set(enc->priv_data, "vbr", "on", 0);
    av_opt_set(enc->priv_data, "application", "audio", 0);
    av_opt_set_double(enc->priv_data, "frame_duration", 20.0, 0);
    if (s->complexity >= 0 && s->complexity <= 10) {
        enc->compression_level = s->complexity;
    }
    if ((ret = avcodec_open2(enc, encCodec, NULL)) < 0) { res.err = ret; goto cleanup; }
    res.pre_skip = (uint16_t)enc->initial_padding;
    int frame_size = enc->frame_size > 0 ? enc->frame_size : 960;

    AVChannelLayout inLayout;
    if (dec->ch_layout.nb_channels > 0) av_channel_layout_copy(&inLayout, &dec->ch_layout);
    else av_channel_layout_default(&inLayout, 1);
    ret = swr_alloc_set_opts2(&swr, &mono, AV_SAMPLE_FMT_FLT, 48000,
                              &inLayout, dec->sample_fmt, dec->sample_rate, 0, NULL);
    av_channel_layout_uninit(&inLayout);
    if (ret < 0 || (ret = swr_init(swr)) < 0) { res.err = ret; goto cleanup; }

    int eof = 0;
    while (!eof) {
        ret = av_read_frame(fmt, s->inPkt);
        if (ret == AVERROR_EOF) {
            eof = 1;
            avcodec_send_packet(dec, NULL);
        } else if (ret < 0) {
            res.err = ret; goto cleanup;
        } else {
            if (s->inPkt->stream_index != streamIdx) {
                av_packet_unref(s->inPkt);
                continue;
            }
            ret = avcodec_send_packet(dec, s->inPkt);
            av_packet_unref(s->inPkt);
            if (ret < 0 && ret != AVERROR(EAGAIN)) { res.err = ret; goto cleanup; }
        }

        while ((ret = avcodec_receive_frame(dec, s->decFrame)) == 0) {
            int out_max = swr_get_out_samples(swr, s->decFrame->nb_samples);
            if (out_max < 0) { res.err = out_max; goto cleanup; }
            if (fifo_len + out_max > s->fifo_cap) {
                int ncap = s->fifo_cap * 2;
                while (ncap < fifo_len + out_max) ncap *= 2;
                float *nf = (float *)realloc(s->fifo, (size_t)ncap * sizeof(float));
                if (!nf) { res.err = AVERROR(ENOMEM); goto cleanup; }
                s->fifo = nf;
                s->fifo_cap = ncap;
            }
            uint8_t *out_ptr = (uint8_t *)(s->fifo + fifo_len);
            int conv = swr_convert(swr, &out_ptr, out_max,
                                   (const uint8_t **)s->decFrame->extended_data, s->decFrame->nb_samples);
            if (conv < 0) { res.err = conv; goto cleanup; }
            if (s->gain_lin != 1.0f) {
                for (int i = 0; i < conv; i++) {
                    float v = s->fifo[fifo_len + i] * s->gain_lin;
                    if (v > 1.0f) v = 1.0f;
                    else if (v < -1.0f) v = -1.0f;
                    s->fifo[fifo_len + i] = v;
                }
            }
            fifo_len += conv;
            total_in += conv;
            av_frame_unref(s->decFrame);

            while (fifo_len >= frame_size) {
                if ((ret = av_frame_make_writable(s->encFrame)) < 0) { res.err = ret; goto cleanup; }
                s->encFrame->nb_samples = frame_size;
                s->encFrame->pts = next_pts;
                next_pts += frame_size;
                memcpy(s->encFrame->data[0], s->fifo, (size_t)frame_size * sizeof(float));
                fifo_len -= frame_size;
                if (fifo_len > 0) memmove(s->fifo, s->fifo + frame_size, (size_t)fifo_len * sizeof(float));
                if ((ret = avcodec_send_frame(enc, s->encFrame)) < 0) { res.err = ret; goto cleanup; }
                if ((ret = drain_encoder(enc, s->outPkt, &s->data, &s->sizes)) < 0) { res.err = ret; goto cleanup; }
            }
        }
        if (ret != AVERROR(EAGAIN) && ret != AVERROR_EOF) { res.err = ret; goto cleanup; }
    }

    for (;;) {
        int out_max = swr_get_out_samples(swr, 0);
        if (out_max <= 0) break;
        if (fifo_len + out_max > s->fifo_cap) {
            int ncap = s->fifo_cap * 2;
            while (ncap < fifo_len + out_max) ncap *= 2;
            float *nf = (float *)realloc(s->fifo, (size_t)ncap * sizeof(float));
            if (!nf) { res.err = AVERROR(ENOMEM); goto cleanup; }
            s->fifo = nf;
            s->fifo_cap = ncap;
        }
        uint8_t *out_ptr = (uint8_t *)(s->fifo + fifo_len);
        int conv = swr_convert(swr, &out_ptr, out_max, NULL, 0);
        if (conv <= 0) break;
        if (s->gain_lin != 1.0f) {
            for (int i = 0; i < conv; i++) {
                float v = s->fifo[fifo_len + i] * s->gain_lin;
                if (v > 1.0f) v = 1.0f;
                else if (v < -1.0f) v = -1.0f;
                s->fifo[fifo_len + i] = v;
            }
        }
        fifo_len += conv;
        total_in += conv;
    }

    while (fifo_len > 0) {
        if ((ret = av_frame_make_writable(s->encFrame)) < 0) { res.err = ret; goto cleanup; }
        int take = fifo_len >= frame_size ? frame_size : fifo_len;
        s->encFrame->nb_samples = frame_size;
        s->encFrame->pts = next_pts;
        next_pts += frame_size;
        memcpy(s->encFrame->data[0], s->fifo, (size_t)take * sizeof(float));
        if (take < frame_size) {
            memset(((float *)s->encFrame->data[0]) + take, 0, (size_t)(frame_size - take) * sizeof(float));
        }
        fifo_len -= take;
        if (fifo_len > 0) memmove(s->fifo, s->fifo + take, (size_t)fifo_len * sizeof(float));
        if ((ret = avcodec_send_frame(enc, s->encFrame)) < 0) { res.err = ret; goto cleanup; }
        if ((ret = drain_encoder(enc, s->outPkt, &s->data, &s->sizes)) < 0) { res.err = ret; goto cleanup; }
    }

    if ((ret = avcodec_send_frame(enc, NULL)) < 0) { res.err = ret; goto cleanup; }
    if ((ret = drain_encoder(enc, s->outPkt, &s->data, &s->sizes)) < 0) { res.err = ret; goto cleanup; }

    res.pkt_data = s->data.data;
    res.pkt_data_len = s->data.len;
    res.pkt_sizes = s->sizes.sizes;
    res.pkt_count = s->sizes.count;
    res.total_samples = (uint64_t)total_in;

cleanup:
    swr_free(&swr);
    avcodec_free_context(&enc);
    avcodec_free_context(&dec);
    avformat_close_input(&fmt);
    s->avio_buf = avio->buffer;
    avio->buffer = NULL;
    avio_context_free(&avio);
    return res;
}
*/
import "C"

import (
	"context"
	"fmt"
	"math"
	"strconv"
	"strings"
	"unsafe"
)

// LibavEncoder encodes MP3/BIK audio directly in-process using the bundled
// libavformat/libavcodec/libswresample DLLs (no ffmpeg.exe process spawns).
type LibavEncoder struct {
	Bitrate    int64
	GainDB     float64
	Complexity int // 0..10 (libopus default is 10)
	gainLin    float32
}

// NewLibavEncoder parses bitrate (e.g. "96k") and gainDB (e.g. "-4.6").
func NewLibavEncoder(bitrateStr, gainDBStr string) (*LibavEncoder, error) {
	br, err := parseBitrate(bitrateStr)
	if err != nil {
		return nil, err
	}
	var gain float64
	if gainDBStr != "" && gainDBStr != "0" {
		v, err := strconv.ParseFloat(strings.TrimSpace(gainDBStr), 64)
		if err != nil {
			return nil, fmt.Errorf("invalid OPUS_GAIN_DB %q: %w", gainDBStr, err)
		}
		gain = v
	}
	gainLin := float32(1.0)
	if gain != 0 {
		gainLin = float32(math.Pow(10.0, gain/20.0))
	}
	return &LibavEncoder{
		Bitrate:    br,
		GainDB:     gain,
		Complexity: 3,
		gainLin:    gainLin,
	}, nil
}

func parseBitrate(s string) (int64, error) {
	s = strings.ToLower(strings.TrimSpace(s))
	if s == "" {
		return 96000, nil
	}
	mult := int64(1)
	if strings.HasSuffix(s, "k") {
		mult = 1000
		s = strings.TrimSuffix(s, "k")
	}
	v, err := strconv.ParseInt(s, 10, 64)
	if err != nil || v <= 0 {
		return 0, fmt.Errorf("invalid bitrate %q", s)
	}
	return v * mult, nil
}

// EncodeBytes decodes input audio bytes from memory and encodes directly to Wwise OPUS_WEM.
func (e *LibavEncoder) EncodeBytes(ctx context.Context, input []byte) ([]byte, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	if len(input) == 0 {
		return nil, fmt.Errorf("empty audio input")
	}
	res := C.encode_bytes_libav(
		(*C.uint8_t)(unsafe.Pointer(&input[0])),
		C.int(len(input)),
		C.int64_t(e.Bitrate),
		C.float(e.gainLin),
		C.int(e.Complexity),
	)
	defer C.free_result(&res)
	return resultToWem(&res)
}

// EncodeFile opens a media file (e.g. OblivionIntro.bik) and encodes its audio track
// directly to Wwise OPUS_WEM in-process.
func (e *LibavEncoder) EncodeFile(ctx context.Context, inputPath string) ([]byte, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	cpath := C.CString(inputPath)
	defer C.free(unsafe.Pointer(cpath))
	res := C.encode_file_libav(cpath, C.int64_t(e.Bitrate), C.float(e.gainLin), C.int(e.Complexity))
	defer C.free_result(&res)
	return resultToWem(&res)
}

// LibavSession holds reusable per-worker frames, packets, FIFO, output buffers,
// and AVIO buffer so they are allocated only once per worker goroutine.
type LibavSession struct {
	ctx *C.LibavSessionCtx
}

// NewSession opens a reusable worker-local encoding session.
func (e *LibavEncoder) NewSession() (*LibavSession, error) {
	ctx := C.session_open(C.int64_t(e.Bitrate), C.float(e.gainLin), C.int(e.Complexity))
	if ctx == nil {
		return nil, fmt.Errorf("failed to open reusable libav session")
	}
	return &LibavSession{ctx: ctx}, nil
}

// Close releases all C resources held by the session.
func (s *LibavSession) Close() {
	if s != nil && s.ctx != nil {
		C.session_close(s.ctx)
		s.ctx = nil
	}
}

// EncodeBytes encodes input audio bytes using the reusable session buffers.
func (s *LibavSession) EncodeBytes(ctx context.Context, input []byte) ([]byte, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	if len(input) == 0 {
		return nil, fmt.Errorf("empty audio input")
	}
	res := C.session_encode_bytes(s.ctx, (*C.uint8_t)(unsafe.Pointer(&input[0])), C.int(len(input)))
	// Note: pkt_data/pkt_sizes are owned by s.ctx and reused; do NOT call free_result!
	return resultToWem(&res)
}

func resultToWem(res *C.EncodeResult) ([]byte, error) {
	if res.err != 0 {
		return nil, fmt.Errorf("libav encode failed (code %d)", int(res.err))
	}
	if res.pkt_count == 0 {
		return nil, fmt.Errorf("libav produced 0 Opus packets")
	}
	rawData := C.GoBytes(unsafe.Pointer(res.pkt_data), C.int(res.pkt_data_len))
	sizes := unsafe.Slice((*uint32)(unsafe.Pointer(res.pkt_sizes)), int(res.pkt_count))

	packets := make([][]byte, int(res.pkt_count))
	off := 0
	for i, sz := range sizes {
		n := int(sz)
		packets[i] = rawData[off : off+n]
		off += n
	}

	preSkip := uint16(res.pre_skip)
	st := &OggStream{
		Packets:      packets,
		PreSkip:      preSkip,
		FinalGranule: uint64(res.total_samples) + uint64(preSkip),
	}
	wem, err := BuildWem(st)
	if err != nil {
		return nil, fmt.Errorf("build wem: %w", err)
	}
	if _, err := ValidateWem(wem); err != nil {
		return nil, fmt.Errorf("validate wem: %w", err)
	}
	return wem, nil
}
