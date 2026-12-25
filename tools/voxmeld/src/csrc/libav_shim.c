#ifdef _WIN32

#define WIN32_LEAN_AND_MEAN
#include <windows.h>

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

/* Function pointer table loaded dynamically from FFmpeg DLLs so MSVC and GNU
   builds link identically without needing .lib import library conversion. */
typedef struct {
    int loaded;
    int err;

    /* avutil-61.dll */
    void (*av_log_set_level)(int);
    int (*av_opt_set)(void *, const char *, const char *, int);
    int (*av_opt_set_double)(void *, const char *, double, int);
    int (*av_channel_layout_copy)(AVChannelLayout *, const AVChannelLayout *);
    void (*av_channel_layout_default)(AVChannelLayout *, int);
    void (*av_channel_layout_uninit)(AVChannelLayout *);
    AVFrame *(*av_frame_alloc)(void);
    void (*av_frame_free)(AVFrame **);
    int (*av_frame_get_buffer)(AVFrame *, int);
    int (*av_frame_make_writable)(AVFrame *);
    void (*av_frame_unref)(AVFrame *);
    void *(*av_malloc)(size_t);
    void (*av_free)(void *);
    void (*av_freep)(void *);

    /* avformat-63.dll */
    AVIOContext *(*avio_alloc_context)(unsigned char *, int, int, void *,
        int (*)(void *, uint8_t *, int),
        int (*)(void *, const uint8_t *, int),
        int64_t (*)(void *, int64_t, int));
    void (*avio_context_free)(AVIOContext **);
    AVFormatContext *(*avformat_alloc_context)(void);
    void (*avformat_free_context)(AVFormatContext *);
    int (*avformat_open_input)(AVFormatContext **, const char *, const AVInputFormat *, AVDictionary **);
    void (*avformat_close_input)(AVFormatContext **);
    int (*avformat_find_stream_info)(AVFormatContext *, AVDictionary **);
    int (*av_find_best_stream)(AVFormatContext *, enum AVMediaType, int, int, const AVCodec **, int);
    int (*av_read_frame)(AVFormatContext *, AVPacket *);

    /* avcodec-63.dll */
    AVCodecContext *(*avcodec_alloc_context3)(const AVCodec *);
    void (*avcodec_free_context)(AVCodecContext **);
    int (*avcodec_parameters_to_context)(AVCodecContext *, const AVCodecParameters *);
    int (*avcodec_open2)(AVCodecContext *, const AVCodec *, AVDictionary **);
    const AVCodec *(*avcodec_find_encoder_by_name)(const char *);
    int (*avcodec_send_packet)(AVCodecContext *, const AVPacket *);
    int (*avcodec_receive_packet)(AVCodecContext *, AVPacket *);
    int (*avcodec_send_frame)(AVCodecContext *, const AVFrame *);
    int (*avcodec_receive_frame)(AVCodecContext *, AVFrame *);
    AVPacket *(*av_packet_alloc)(void);
    void (*av_packet_free)(AVPacket **);
    void (*av_packet_unref)(AVPacket *);

    /* swresample-7.dll */
    int (*swr_alloc_set_opts2)(struct SwrContext **, const AVChannelLayout *, enum AVSampleFormat, int,
        const AVChannelLayout *, enum AVSampleFormat, int, int, void *);
    int (*swr_init)(struct SwrContext *);
    void (*swr_free)(struct SwrContext **);
    int (*swr_get_out_samples)(struct SwrContext *, int);
    int (*swr_convert)(struct SwrContext *, uint8_t * const *, int, const uint8_t * const *, int);
} FFmpegApi;

static FFmpegApi g_ff = {0};
static INIT_ONCE g_init_once = INIT_ONCE_STATIC_INIT;

static HMODULE load_dll(const char *dll_dir, const char *name) {
    HMODULE h = LoadLibraryA(name);
    if (h) return h;
    if (dll_dir && dll_dir[0] != '\0') {
        char full[1024];
        size_t dlen = strlen(dll_dir);
        size_t nlen = strlen(name);
        if (dlen + 1 + nlen + 1 < sizeof(full)) {
            memcpy(full, dll_dir, dlen);
            full[dlen] = '\\';
            memcpy(full + dlen + 1, name, nlen + 1);
            h = LoadLibraryExA(full, NULL, LOAD_WITH_ALTERED_SEARCH_PATH);
        }
    }
    return h;
}

#define LOAD_SYM(mod, field) do { \
    *(void **)(&g_ff.field) = (void *)GetProcAddress((mod), #field); \
    if (!g_ff.field) { g_ff.err = -2; return FALSE; } \
} while (0)

static BOOL CALLBACK init_ffmpeg_once(PINIT_ONCE once, PVOID param, PVOID *ctx) {
    (void)once;
    (void)ctx;
    const char *dll_dir = (const char *)param;

    HMODULE h_util = load_dll(dll_dir, "avutil-61.dll");
    HMODULE h_swr = load_dll(dll_dir, "swresample-7.dll");
    HMODULE h_codec = load_dll(dll_dir, "avcodec-63.dll");
    HMODULE h_fmt = load_dll(dll_dir, "avformat-63.dll");
    if (!h_util || !h_swr || !h_codec || !h_fmt) {
        g_ff.err = -1;
        return FALSE;
    }

    LOAD_SYM(h_util, av_log_set_level);
    LOAD_SYM(h_util, av_opt_set);
    LOAD_SYM(h_util, av_opt_set_double);
    LOAD_SYM(h_util, av_channel_layout_copy);
    LOAD_SYM(h_util, av_channel_layout_default);
    LOAD_SYM(h_util, av_channel_layout_uninit);
    LOAD_SYM(h_util, av_frame_alloc);
    LOAD_SYM(h_util, av_frame_free);
    LOAD_SYM(h_util, av_frame_get_buffer);
    LOAD_SYM(h_util, av_frame_make_writable);
    LOAD_SYM(h_util, av_frame_unref);
    LOAD_SYM(h_util, av_malloc);
    LOAD_SYM(h_util, av_free);
    LOAD_SYM(h_util, av_freep);

    LOAD_SYM(h_fmt, avio_alloc_context);
    LOAD_SYM(h_fmt, avio_context_free);
    LOAD_SYM(h_fmt, avformat_alloc_context);
    LOAD_SYM(h_fmt, avformat_free_context);
    LOAD_SYM(h_fmt, avformat_open_input);
    LOAD_SYM(h_fmt, avformat_close_input);
    LOAD_SYM(h_fmt, avformat_find_stream_info);
    LOAD_SYM(h_fmt, av_find_best_stream);
    LOAD_SYM(h_fmt, av_read_frame);

    LOAD_SYM(h_codec, avcodec_alloc_context3);
    LOAD_SYM(h_codec, avcodec_free_context);
    LOAD_SYM(h_codec, avcodec_parameters_to_context);
    LOAD_SYM(h_codec, avcodec_open2);
    LOAD_SYM(h_codec, avcodec_find_encoder_by_name);
    LOAD_SYM(h_codec, avcodec_send_packet);
    LOAD_SYM(h_codec, avcodec_receive_packet);
    LOAD_SYM(h_codec, avcodec_send_frame);
    LOAD_SYM(h_codec, avcodec_receive_frame);
    LOAD_SYM(h_codec, av_packet_alloc);
    LOAD_SYM(h_codec, av_packet_free);
    LOAD_SYM(h_codec, av_packet_unref);

    LOAD_SYM(h_swr, swr_alloc_set_opts2);
    LOAD_SYM(h_swr, swr_init);
    LOAD_SYM(h_swr, swr_free);
    LOAD_SYM(h_swr, swr_get_out_samples);
    LOAD_SYM(h_swr, swr_convert);

    g_ff.loaded = 1;
    g_ff.err = 0;
    return TRUE;
}

int voxmeld_libav_init(const char *dll_dir) {
    InitOnceExecuteOnce(&g_init_once, init_ffmpeg_once, (PVOID)dll_dir, NULL);
    return g_ff.loaded ? 0 : (g_ff.err ? g_ff.err : -1);
}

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

void voxmeld_free_result(EncodeResult *res) {
    free(res->pkt_data);
    free(res->pkt_sizes);
    res->pkt_data = NULL;
    res->pkt_sizes = NULL;
}

static int drain_encoder(AVCodecContext *enc, AVPacket *pkt, ByteBuf *data, SizeVec *sizes) {
    int ret;
    while ((ret = g_ff.avcodec_receive_packet(enc, pkt)) == 0) {
        if (pkt->size > 0) {
            if (buf_append(data, pkt->data, (size_t)pkt->size) != 0 ||
                vec_push(sizes, (uint32_t)pkt->size) != 0) {
                g_ff.av_packet_unref(pkt);
                return AVERROR(ENOMEM);
            }
        }
        g_ff.av_packet_unref(pkt);
    }
    if (ret == AVERROR(EAGAIN) || ret == AVERROR_EOF) return 0;
    return ret;
}

static EncodeResult encode_internal(AVFormatContext *fmt, int64_t bitrate, float gain_lin, int complexity) {
    g_ff.av_log_set_level(AV_LOG_ERROR);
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

    int ret = g_ff.avformat_find_stream_info(fmt, NULL);
    if (ret < 0) { res.err = ret; goto cleanup; }

    const AVCodec *decCodec = NULL;
    int streamIdx = g_ff.av_find_best_stream(fmt, AVMEDIA_TYPE_AUDIO, -1, -1, &decCodec, 0);
    if (streamIdx < 0) { res.err = streamIdx; goto cleanup; }

    AVStream *st = fmt->streams[streamIdx];
    dec = g_ff.avcodec_alloc_context3(decCodec);
    if (!dec) { res.err = AVERROR(ENOMEM); goto cleanup; }
    if ((ret = g_ff.avcodec_parameters_to_context(dec, st->codecpar)) < 0) { res.err = ret; goto cleanup; }
    if ((ret = g_ff.avcodec_open2(dec, decCodec, NULL)) < 0) { res.err = ret; goto cleanup; }

    const AVCodec *encCodec = g_ff.avcodec_find_encoder_by_name("libopus");
    if (!encCodec) { res.err = AVERROR_ENCODER_NOT_FOUND; goto cleanup; }
    enc = g_ff.avcodec_alloc_context3(encCodec);
    if (!enc) { res.err = AVERROR(ENOMEM); goto cleanup; }

    AVChannelLayout mono = AV_CHANNEL_LAYOUT_MONO;
    g_ff.av_channel_layout_copy(&enc->ch_layout, &mono);
    enc->sample_rate = 48000;
    enc->sample_fmt = AV_SAMPLE_FMT_FLT;
    enc->bit_rate = bitrate;
    enc->time_base.num = 1;
    enc->time_base.den = 48000;
    g_ff.av_opt_set(enc->priv_data, "vbr", "on", 0);
    g_ff.av_opt_set(enc->priv_data, "application", "audio", 0);
    g_ff.av_opt_set_double(enc->priv_data, "frame_duration", 20.0, 0);
    if (complexity >= 0 && complexity <= 10) {
        enc->compression_level = complexity;
    }

    if ((ret = g_ff.avcodec_open2(enc, encCodec, NULL)) < 0) { res.err = ret; goto cleanup; }
    res.pre_skip = (uint16_t)enc->initial_padding;

    AVChannelLayout inLayout;
    memset(&inLayout, 0, sizeof(inLayout));
    if (dec->ch_layout.nb_channels > 0) {
        g_ff.av_channel_layout_copy(&inLayout, &dec->ch_layout);
    } else {
        g_ff.av_channel_layout_default(&inLayout, 1);
    }
    ret = g_ff.swr_alloc_set_opts2(&swr, &mono, AV_SAMPLE_FMT_FLT, 48000,
                                   &inLayout, dec->sample_fmt, dec->sample_rate, 0, NULL);
    g_ff.av_channel_layout_uninit(&inLayout);
    if (ret < 0) { res.err = ret; goto cleanup; }
    if ((ret = g_ff.swr_init(swr)) < 0) { res.err = ret; goto cleanup; }

    decFrame = g_ff.av_frame_alloc();
    encFrame = g_ff.av_frame_alloc();
    inPkt = g_ff.av_packet_alloc();
    outPkt = g_ff.av_packet_alloc();
    if (!decFrame || !encFrame || !inPkt || !outPkt) { res.err = AVERROR(ENOMEM); goto cleanup; }

    encFrame->format = AV_SAMPLE_FMT_FLT;
    encFrame->sample_rate = 48000;
    g_ff.av_channel_layout_copy(&encFrame->ch_layout, &mono);
    encFrame->nb_samples = 960;
    if ((ret = g_ff.av_frame_get_buffer(encFrame, 0)) < 0) { res.err = ret; goto cleanup; }

    fifo_cap = 16384;
    fifo = (float *)malloc((size_t)fifo_cap * sizeof(float));
    if (!fifo) { res.err = AVERROR(ENOMEM); goto cleanup; }

    int frame_size = enc->frame_size > 0 ? enc->frame_size : 960;

    int eof = 0;
    while (!eof) {
        ret = g_ff.av_read_frame(fmt, inPkt);
        if (ret == AVERROR_EOF) {
            eof = 1;
            g_ff.avcodec_send_packet(dec, NULL);
        } else if (ret < 0) {
            res.err = ret;
            goto cleanup;
        } else {
            if (inPkt->stream_index != streamIdx) {
                g_ff.av_packet_unref(inPkt);
                continue;
            }
            ret = g_ff.avcodec_send_packet(dec, inPkt);
            g_ff.av_packet_unref(inPkt);
            if (ret < 0 && ret != AVERROR(EAGAIN)) {
                res.err = ret;
                goto cleanup;
            }
        }

        while ((ret = g_ff.avcodec_receive_frame(dec, decFrame)) == 0) {
            int out_max = g_ff.swr_get_out_samples(swr, decFrame->nb_samples);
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
            int conv = g_ff.swr_convert(swr, &out_ptr, out_max,
                                        (const uint8_t * const *)decFrame->extended_data, decFrame->nb_samples);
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
            g_ff.av_frame_unref(decFrame);

            while (fifo_len >= frame_size) {
                if ((ret = g_ff.av_frame_make_writable(encFrame)) < 0) { res.err = ret; goto cleanup; }
                encFrame->nb_samples = frame_size;
                encFrame->pts = next_pts;
                next_pts += frame_size;
                memcpy(encFrame->data[0], fifo, (size_t)frame_size * sizeof(float));
                fifo_len -= frame_size;
                if (fifo_len > 0) {
                    memmove(fifo, fifo + frame_size, (size_t)fifo_len * sizeof(float));
                }
                if ((ret = g_ff.avcodec_send_frame(enc, encFrame)) < 0) { res.err = ret; goto cleanup; }
                if ((ret = drain_encoder(enc, outPkt, &data, &sizes)) < 0) { res.err = ret; goto cleanup; }
            }
        }
        if (ret != AVERROR(EAGAIN) && ret != AVERROR_EOF) {
            res.err = ret;
            goto cleanup;
        }
    }

    for (;;) {
        int out_max = g_ff.swr_get_out_samples(swr, 0);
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
        int conv = g_ff.swr_convert(swr, &out_ptr, out_max, NULL, 0);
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

    while (fifo_len > 0) {
        if ((ret = g_ff.av_frame_make_writable(encFrame)) < 0) { res.err = ret; goto cleanup; }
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
        if ((ret = g_ff.avcodec_send_frame(enc, encFrame)) < 0) { res.err = ret; goto cleanup; }
        if ((ret = drain_encoder(enc, outPkt, &data, &sizes)) < 0) { res.err = ret; goto cleanup; }
    }

    if ((ret = g_ff.avcodec_send_frame(enc, NULL)) < 0) { res.err = ret; goto cleanup; }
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
    g_ff.av_packet_free(&outPkt);
    g_ff.av_packet_free(&inPkt);
    g_ff.av_frame_free(&encFrame);
    g_ff.av_frame_free(&decFrame);
    g_ff.swr_free(&swr);
    g_ff.avcodec_free_context(&enc);
    g_ff.avcodec_free_context(&dec);
    return res;
}

EncodeResult voxmeld_encode_bytes_libav(const uint8_t *buf, int len, int64_t bitrate, float gain_lin, int complexity) {
    EncodeResult res;
    memset(&res, 0, sizeof(res));
    if (!g_ff.loaded) { res.err = -1; return res; }

    MemReader reader = { buf, len, 0 };
    uint8_t *avio_buf = (uint8_t *)g_ff.av_malloc(32768);
    if (!avio_buf) { res.err = AVERROR(ENOMEM); return res; }

    AVIOContext *avio = g_ff.avio_alloc_context(avio_buf, 32768, 0, &reader, mem_read, NULL, mem_seek);
    if (!avio) { g_ff.av_free(avio_buf); res.err = AVERROR(ENOMEM); return res; }

    AVFormatContext *fmt = g_ff.avformat_alloc_context();
    if (!fmt) {
        g_ff.av_freep(&avio->buffer);
        g_ff.avio_context_free(&avio);
        res.err = AVERROR(ENOMEM);
        return res;
    }
    fmt->pb = avio;
    fmt->flags |= AVFMT_FLAG_CUSTOM_IO;

    int ret = g_ff.avformat_open_input(&fmt, NULL, NULL, NULL);
    if (ret < 0) {
        if (fmt) g_ff.avformat_free_context(fmt);
        g_ff.av_freep(&avio->buffer);
        g_ff.avio_context_free(&avio);
        res.err = ret;
        return res;
    }

    res = encode_internal(fmt, bitrate, gain_lin, complexity);
    g_ff.avformat_close_input(&fmt);
    g_ff.av_freep(&avio->buffer);
    g_ff.avio_context_free(&avio);
    return res;
}

EncodeResult voxmeld_encode_file_libav(const char *path, int64_t bitrate, float gain_lin, int complexity) {
    EncodeResult res;
    memset(&res, 0, sizeof(res));
    if (!g_ff.loaded) { res.err = -1; return res; }

    AVFormatContext *fmt = NULL;
    int ret = g_ff.avformat_open_input(&fmt, path, NULL, NULL);
    if (ret < 0) {
        res.err = ret;
        return res;
    }
    res = encode_internal(fmt, bitrate, gain_lin, complexity);
    g_ff.avformat_close_input(&fmt);
    return res;
}

#endif
