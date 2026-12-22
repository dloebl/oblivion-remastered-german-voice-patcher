package wem

import (
	"bytes"
	"context"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
)

// Encoder converts raw audio bytes (e.g. MP3) or a media file (e.g. BIK)
// into a Wwise OPUS_WEM (0x3041) byte slice.
type Encoder interface {
	EncodeBytes(ctx context.Context, input []byte) ([]byte, error)
	EncodeFile(ctx context.Context, inputPath string) ([]byte, error)
}

// FFmpegEncoder encodes audio into Wwise Opus using ffmpeg/libopus via pipes.
// It uses explicit -frame_duration 20 so packets match Wwise's 960-sample frame size.
type FFmpegEncoder struct {
	FFmpegPath string
	Bitrate    string
	GainDB     float64
}

// NewFFmpegEncoder creates an FFmpegEncoder with validated gain string.
func NewFFmpegEncoder(ffmpegPath, bitrate, gainDBStr string) (*FFmpegEncoder, error) {
	if ffmpegPath == "" {
		return nil, fmt.Errorf("ffmpeg path must not be empty")
	}
	if bitrate == "" {
		bitrate = "96k"
	}
	var gain float64
	if gainDBStr != "" && gainDBStr != "0" {
		v, err := strconv.ParseFloat(strings.TrimSpace(gainDBStr), 64)
		if err != nil {
			return nil, fmt.Errorf("invalid OPUS_GAIN_DB %q: %w", gainDBStr, err)
		}
		gain = v
	}
	return &FFmpegEncoder{
		FFmpegPath: ffmpegPath,
		Bitrate:    bitrate,
		GainDB:     gain,
	}, nil
}

// FindFFmpeg locates ffmpeg.exe relative to repoRoot, next to the executable, or in PATH.
func FindFFmpeg(repoRoot string) (string, error) {
	candidates := []string{
		filepath.Join(repoRoot, "tools", "sound2wem", "ffmpeg-master-latest-win64-gpl-shared", "bin", "ffmpeg.exe"),
		filepath.Join(repoRoot, "sound2wem", "ffmpeg-master-latest-win64-gpl-shared", "bin", "ffmpeg.exe"),
	}
	if exe, err := os.Executable(); err == nil {
		exeDir := filepath.Dir(exe)
		candidates = append(candidates,
			filepath.Join(exeDir, "..", "sound2wem", "ffmpeg-master-latest-win64-gpl-shared", "bin", "ffmpeg.exe"),
		)
	}
	for _, c := range candidates {
		if info, err := os.Stat(c); err == nil && !info.IsDir() {
			return c, nil
		}
	}
	if p, err := exec.LookPath("ffmpeg"); err == nil {
		return p, nil
	}
	return "", fmt.Errorf("ffmpeg.exe not found (checked tools/sound2wem/... and PATH)")
}

func (e *FFmpegEncoder) buildArgs(inputSpec string) []string {
	args := []string{
		"-hide_banner", "-loglevel", "error",
		"-i", inputSpec,
		"-vn",
	}
	if e.GainDB != 0 {
		args = append(args, "-af", fmt.Sprintf("volume=%.2fdB", e.GainDB))
	}
	args = append(args,
		"-ac", "1",
		"-ar", fmt.Sprint(SampleRate),
		"-c:a", "libopus",
		"-b:a", e.Bitrate,
		"-vbr", "on",
		"-application", "audio",
		"-frame_duration", "20",
		"-f", "opus",
		"pipe:1",
	)
	return args
}

// EncodeBytes streams input bytes through ffmpeg stdin/stdout and wraps the
// resulting Opus packets in a Wwise OPUS_WEM container.
func (e *FFmpegEncoder) EncodeBytes(ctx context.Context, input []byte) ([]byte, error) {
	cmd := exec.CommandContext(ctx, e.FFmpegPath, e.buildArgs("pipe:0")...)
	cmd.Stdin = bytes.NewReader(input)
	return e.runAndWrap(cmd)
}

// EncodeFile encodes a file on disk (useful for seekable containers like BIK videos)
// via ffmpeg stdout pipe and wraps the Opus packets in a Wwise OPUS_WEM container.
func (e *FFmpegEncoder) EncodeFile(ctx context.Context, inputPath string) ([]byte, error) {
	cmd := exec.CommandContext(ctx, e.FFmpegPath, e.buildArgs(inputPath)...)
	return e.runAndWrap(cmd)
}

func (e *FFmpegEncoder) runAndWrap(cmd *exec.Cmd) ([]byte, error) {
	var stdout, stderr bytes.Buffer
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil {
		msg := strings.TrimSpace(stderr.String())
		if msg != "" {
			return nil, fmt.Errorf("ffmpeg: %w (%s)", err, msg)
		}
		return nil, fmt.Errorf("ffmpeg: %w", err)
	}

	st, err := ParseOggOpus(stdout.Bytes())
	if err != nil {
		return nil, fmt.Errorf("parse ogg opus: %w", err)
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
