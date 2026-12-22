package pak

import (
	"fmt"
	"os"
	"path/filepath"
	"sync"
	"syscall"
	"unsafe"
)

var (
	oodleOnce sync.Once
	oodleProc *syscall.LazyProc
	oodleErr  error
)

func loadOodle(searchPaths ...string) (*syscall.LazyProc, error) {
	oodleOnce.Do(func() {
		candidates := append([]string(nil), searchPaths...)
		if exe, err := os.Executable(); err == nil {
			exeDir := filepath.Dir(exe)
			candidates = append(candidates,
				filepath.Join(exeDir, "oo2core_9_win64.dll"),
				filepath.Join(exeDir, "..", "repak", "oo2core_9_win64.dll"),
			)
		}
		candidates = append(candidates, "oo2core_9_win64.dll")

		var lastErr error
		for _, p := range candidates {
			if p == "" {
				continue
			}
			if _, err := os.Stat(p); err != nil {
				lastErr = err
				continue
			}
			dll := syscall.NewLazyDLL(p)
			if err := dll.Load(); err != nil {
				lastErr = err
				continue
			}
			proc := dll.NewProc("OodleLZ_Decompress")
			if err := proc.Find(); err != nil {
				lastErr = err
				continue
			}
			oodleProc = proc
			return
		}
		if lastErr == nil {
			lastErr = fmt.Errorf("oo2core_9_win64.dll not found")
		}
		oodleErr = fmt.Errorf("load Oodle DLL: %w", lastErr)
	})
	return oodleProc, oodleErr
}

// decompressOodle decompresses a single Oodle-compressed block using oo2core_9_win64.dll.
func decompressOodle(src []byte, rawLen int) ([]byte, error) {
	proc, err := loadOodle()
	if err != nil {
		return nil, err
	}
	if len(src) == 0 || rawLen <= 0 {
		return nil, fmt.Errorf("invalid Oodle buffer sizes (src=%d, raw=%d)", len(src), rawLen)
	}
	dst := make([]byte, rawLen)
	// OodleLZ_Decompress(compBuf, compBufSize, rawBuf, rawLen,
	//   fuzzSafe=1, checkCRC=0, verbosity=0,
	//   decBufBase=0, decBufSize=0, fpCallback=0, callbackUserData=0,
	//   decoderMemory=0, decoderMemorySize=0, threadPhase=3)
	r1, _, _ := proc.Call(
		uintptr(unsafe.Pointer(&src[0])),
		uintptr(len(src)),
		uintptr(unsafe.Pointer(&dst[0])),
		uintptr(rawLen),
		1, 0, 0,
		0, 0, 0, 0,
		0, 0, 3,
	)
	if int64(r1) != int64(rawLen) {
		return nil, fmt.Errorf("OodleLZ_Decompress returned %d, expected %d", int64(r1), rawLen)
	}
	return dst, nil
}
