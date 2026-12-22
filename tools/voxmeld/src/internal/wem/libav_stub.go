//go:build !cgo || !windows

package wem

import (
	"context"
	"errors"
)

// LibavEncoder stub for non-CGO or non-Windows builds.
type LibavEncoder struct {
	Complexity int
}

func NewLibavEncoder(bitrateStr, gainDBStr string) (*LibavEncoder, error) {
	return nil, errors.New("in-process libav encoder requires CGO on Windows")
}

func (e *LibavEncoder) EncodeBytes(ctx context.Context, input []byte) ([]byte, error) {
	return nil, errors.New("in-process libav encoder requires CGO on Windows")
}

func (e *LibavEncoder) EncodeFile(ctx context.Context, inputPath string) ([]byte, error) {
	return nil, errors.New("in-process libav encoder requires CGO on Windows")
}

type LibavSession struct{}

func (e *LibavEncoder) NewSession() (*LibavSession, error) {
	return nil, errors.New("in-process libav encoder requires CGO on Windows")
}

func (s *LibavSession) Close() {}

func (s *LibavSession) EncodeBytes(ctx context.Context, input []byte) ([]byte, error) {
	return nil, errors.New("in-process libav encoder requires CGO on Windows")
}
