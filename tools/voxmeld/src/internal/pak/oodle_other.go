//go:build !windows

package pak

import "errors"

func decompressOodle(src []byte, rawLen int) ([]byte, error) {
	return nil, errors.New("Oodle decompression is only supported on Windows with oo2core_9_win64.dll")
}
