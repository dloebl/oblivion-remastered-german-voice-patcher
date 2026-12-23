package pak

import (
	"bufio"
	"bytes"
	"compress/zlib"
	"crypto/sha1"
	"encoding/binary"
	"errors"
	"fmt"
	"io"
	"os"
	"path"
	"path/filepath"
	"sort"
	"strings"

	"github.com/dloebl/voxmeld/internal/kraken"
)

const (
	// Magic is the Unreal Engine PAK footer magic number.
	Magic uint32 = 0x5A6F12E1
	// VersionV11 is UE 4.26+ / UE 5 PAK version 11 (PathHashIndex + FullDirectoryIndex).
	VersionV11 uint32 = 11
	// FooterSizeV11 is the exact size of a V11 footer (guid+enc+magic+ver+off+size+hash+5*32).
	FooterSizeV11 = 16 + 1 + 4 + 4 + 8 + 8 + 20 + 5*32 // 221 bytes
	// EntryHeaderSize is the size of an uncompressed inline file entry header.
	EntryHeaderSize = 8 + 8 + 8 + 4 + 20 + 1 + 4 // 53 bytes
)

// Writer streams files sequentially into an unencrypted, uncompressed UE PAK V11
// archive, keeping only small index metadata in memory until Close writes the
// index and footer.
type Writer struct {
	file       *os.File
	bw         *bufio.Writer
	mountPoint string
	offset     uint64
	entries    []writtenEntry
	closed     bool
}

type writtenEntry struct {
	path   string // forward-slash relative to mountPoint, no leading slash
	offset uint64
	size   uint64
}

// Create creates a new streaming PAK V11 file at dstPath with the given mountPoint
// (for Oblivion Remastered mods: "../../../OblivionRemastered").
func Create(dstPath, mountPoint string) (*Writer, error) {
	if err := os.MkdirAll(filepath.Dir(dstPath), 0o755); err != nil {
		return nil, err
	}
	f, err := os.Create(dstPath)
	if err != nil {
		return nil, err
	}
	return &Writer{
		file:       f,
		bw:         bufio.NewWriterSize(f, 256*1024),
		mountPoint: mountPoint,
	}, nil
}

// WriteFile writes a single file payload sequentially into the PAK stream.
func (w *Writer) WriteFile(relPath string, data []byte) error {
	if w.closed {
		return errors.New("pak writer is closed")
	}
	norm := strings.TrimPrefix(strings.ReplaceAll(relPath, "\\", "/"), "/")
	sum := sha1.Sum(data)
	size := uint64(len(data))

	var hdr [EntryHeaderSize]byte
	// Inline entry record offset is always 0.
	binary.LittleEndian.PutUint64(hdr[8:16], size)
	binary.LittleEndian.PutUint64(hdr[16:24], size)
	// CompressionMethod = 0 (uncompressed)
	copy(hdr[28:48], sum[:])
	// Encrypted = 0, CompressionBlockSize = 0

	entryStart := w.offset
	if _, err := w.bw.Write(hdr[:]); err != nil {
		return err
	}
	if _, err := w.bw.Write(data); err != nil {
		return err
	}
	w.offset += uint64(EntryHeaderSize) + size

	w.entries = append(w.entries, writtenEntry{
		path:   norm,
		offset: entryStart,
		size:   size,
	})
	return nil
}

// EntryCount returns the number of files written so far.
func (w *Writer) EntryCount() int {
	return len(w.entries)
}

// Close flushes all buffered data, writes the V11 EncodedEntries, PathHashIndex,
// FullDirectoryIndex, Primary Index, and 221-byte Footer, and closes the file.
func (w *Writer) Close() error {
	if w.closed {
		return nil
	}
	w.closed = true
	defer w.file.Close()

	// Build EncodedEntries buffer and remember each entry's offset inside it.
	var encodedBuf bytes.Buffer
	encodedOffsets := make([]int32, len(w.entries))
	for i, e := range w.entries {
		encodedOffsets[i] = int32(encodedBuf.Len())
		var flags uint32
		offset32 := e.offset <= 0xFFFFFFFF
		size32 := e.size <= 0xFFFFFFFF
		if offset32 {
			flags |= 1 << 31
		}
		if size32 {
			flags |= 1 << 30
			flags |= 1 << 29
		}
		_ = binary.Write(&encodedBuf, binary.LittleEndian, flags)
		if offset32 {
			_ = binary.Write(&encodedBuf, binary.LittleEndian, uint32(e.offset))
		} else {
			_ = binary.Write(&encodedBuf, binary.LittleEndian, e.offset)
		}
		if size32 {
			_ = binary.Write(&encodedBuf, binary.LittleEndian, uint32(e.size))
		} else {
			_ = binary.Write(&encodedBuf, binary.LittleEndian, e.size)
		}
	}
	encodedBytes := encodedBuf.Bytes()

	// Build PathHashIndex.
	var phiBuf bytes.Buffer
	_ = binary.Write(&phiBuf, binary.LittleEndian, uint32(len(w.entries)))
	for i, e := range w.entries {
		_ = binary.Write(&phiBuf, binary.LittleEndian, pathHashV11(e.path, 0))
		_ = binary.Write(&phiBuf, binary.LittleEndian, encodedOffsets[i])
	}
	_ = binary.Write(&phiBuf, binary.LittleEndian, uint32(0)) // trailing unindexed count
	phiBytes := phiBuf.Bytes()
	phiHash := sha1.Sum(phiBytes)

	// Build FullDirectoryIndex (including all ancestor directories with trailing '/').
	type dirFile struct {
		name      string
		encOffset int32
	}
	dirs := make(map[string][]dirFile)
	dirs["/"] = nil
	for i, e := range w.entries {
		d := path.Dir(e.path)
		name := path.Base(e.path)
		dirKey := "/"
		if d != "." && d != "/" {
			dirKey = d + "/"
			// Ensure every ancestor directory exists in the map.
			parts := strings.Split(d, "/")
			acc := ""
			for _, p := range parts {
				acc += p + "/"
				if _, ok := dirs[acc]; !ok {
					dirs[acc] = nil
				}
			}
		}
		dirs[dirKey] = append(dirs[dirKey], dirFile{name: name, encOffset: encodedOffsets[i]})
	}
	dirKeys := make([]string, 0, len(dirs))
	for k := range dirs {
		dirKeys = append(dirKeys, k)
	}
	sort.Strings(dirKeys)

	var fdiBuf bytes.Buffer
	_ = binary.Write(&fdiBuf, binary.LittleEndian, uint32(len(dirKeys)))
	for _, k := range dirKeys {
		writeFString(&fdiBuf, k)
		files := dirs[k]
		sort.Slice(files, func(a, b int) bool { return files[a].name < files[b].name })
		_ = binary.Write(&fdiBuf, binary.LittleEndian, uint32(len(files)))
		for _, fl := range files {
			writeFString(&fdiBuf, fl.name)
			_ = binary.Write(&fdiBuf, binary.LittleEndian, fl.encOffset)
		}
	}
	fdiBytes := fdiBuf.Bytes()
	fdiHash := sha1.Sum(fdiBytes)

	// Build Primary Index (placeholders filled after we know exact offsets).
	indexOffset := w.offset
	buildPrimaryIndex := func(phiOff, fdiOff uint64) []byte {
		var buf bytes.Buffer
		writeFString(&buf, w.mountPoint)
		_ = binary.Write(&buf, binary.LittleEndian, uint32(len(w.entries)))
		_ = binary.Write(&buf, binary.LittleEndian, uint64(0)) // PathHashSeed

		_ = binary.Write(&buf, binary.LittleEndian, uint32(1)) // HasPathHashIndex
		_ = binary.Write(&buf, binary.LittleEndian, phiOff)
		_ = binary.Write(&buf, binary.LittleEndian, uint64(len(phiBytes)))
		buf.Write(phiHash[:])

		_ = binary.Write(&buf, binary.LittleEndian, uint32(1)) // HasFullDirectoryIndex
		_ = binary.Write(&buf, binary.LittleEndian, fdiOff)
		_ = binary.Write(&buf, binary.LittleEndian, uint64(len(fdiBytes)))
		buf.Write(fdiHash[:])

		_ = binary.Write(&buf, binary.LittleEndian, uint32(len(encodedBytes)))
		buf.Write(encodedBytes)
		_ = binary.Write(&buf, binary.LittleEndian, uint32(0)) // unused legacy count
		return buf.Bytes()
	}

	probe := buildPrimaryIndex(0, 0)
	phiOffset := indexOffset + uint64(len(probe))
	fdiOffset := phiOffset + uint64(len(phiBytes))
	primaryIndex := buildPrimaryIndex(phiOffset, fdiOffset)
	indexHash := sha1.Sum(primaryIndex)

	if _, err := w.bw.Write(primaryIndex); err != nil {
		return err
	}
	if _, err := w.bw.Write(phiBytes); err != nil {
		return err
	}
	if _, err := w.bw.Write(fdiBytes); err != nil {
		return err
	}

	// Write 221-byte V11 Footer.
	var footer [FooterSizeV11]byte
	// [0:16] EncryptionKeyGUID = 0, [16] EncryptedIndex = 0
	binary.LittleEndian.PutUint32(footer[17:21], Magic)
	binary.LittleEndian.PutUint32(footer[21:25], VersionV11)
	binary.LittleEndian.PutUint64(footer[25:33], indexOffset)
	binary.LittleEndian.PutUint64(footer[33:41], uint64(len(primaryIndex)))
	copy(footer[41:61], indexHash[:])
	// [61:221] 5 x 32-byte compression method names (zeros = uncompressed)
	if _, err := w.bw.Write(footer[:]); err != nil {
		return err
	}

	return w.bw.Flush()
}

func writeFString(buf *bytes.Buffer, s string) {
	if s == "" {
		_ = binary.Write(buf, binary.LittleEndian, uint32(0))
		return
	}
	_ = binary.Write(buf, binary.LittleEndian, uint32(len(s)+1))
	buf.WriteString(s)
	buf.WriteByte(0)
}

func readFString(r *bytes.Reader) (string, error) {
	var rawLen int32
	if err := binary.Read(r, binary.LittleEndian, &rawLen); err != nil {
		return "", err
	}
	if rawLen == 0 {
		return "", nil
	}
	if rawLen < 0 {
		// UTF-16LE string
		n := int(-rawLen)
		buf := make([]byte, n*2)
		if _, err := io.ReadFull(r, buf); err != nil {
			return "", err
		}
		var out strings.Builder
		for i := 0; i < n-1; i++ {
			out.WriteByte(buf[i*2])
		}
		return out.String(), nil
	}
	buf := make([]byte, rawLen)
	if _, err := io.ReadFull(r, buf); err != nil {
		return "", err
	}
	return strings.TrimRight(string(buf), "\x00"), nil
}

// pathHashV11 computes the UE4.26+ FNV-1 64-bit hash over UTF-16LE lowercased path bytes.
func pathHashV11(p string, seed uint64) uint64 {
	lower := strings.ToLower(strings.ReplaceAll(p, "\\", "/"))
	const (
		fnvOffset uint64 = 0xcbf29ce484222325
		fnvPrime  uint64 = 0x100000001b3
	)
	h := fnvOffset + seed
	for i := 0; i < len(lower); i++ {
		h ^= uint64(lower[i])
		h *= fnvPrime
		h ^= 0
		h *= fnvPrime
	}
	return h
}

// Entry describes an indexed file inside a PAK V11 archive.
type Entry struct {
	Path               string
	Offset             uint64
	UncompressedSize   uint64
	CompressedSize     uint64
	CompressionMethod  uint32
	Encrypted          bool
	BlockCount         uint32
	CompressionBlkSize uint32
}

// Reader provides selective, index-only reading of unencrypted UE PAK V11 archives.
type Reader struct {
	Path               string
	MountPoint         string
	CompressionMethods []string
	Entries            map[string]Entry

	file *os.File
}

// Open reads only the V11 footer, primary index, and FullDirectoryIndex of path.
func Open(pakPath string) (*Reader, error) {
	f, err := os.Open(pakPath)
	if err != nil {
		return nil, err
	}
	st, err := f.Stat()
	if err != nil {
		_ = f.Close()
		return nil, err
	}
	if st.Size() < FooterSizeV11 {
		_ = f.Close()
		return nil, fmt.Errorf("pak %s too small (%d bytes)", pakPath, st.Size())
	}

	var footer [FooterSizeV11]byte
	if _, err := f.ReadAt(footer[:], st.Size()-FooterSizeV11); err != nil {
		_ = f.Close()
		return nil, fmt.Errorf("read footer: %w", err)
	}
	if footer[16] != 0 {
		_ = f.Close()
		return nil, errors.New("encrypted PAK index is not supported")
	}
	magic := binary.LittleEndian.Uint32(footer[17:21])
	version := binary.LittleEndian.Uint32(footer[21:25])
	if magic != Magic {
		_ = f.Close()
		return nil, fmt.Errorf("invalid PAK magic 0x%08X", magic)
	}
	if version != VersionV11 {
		_ = f.Close()
		return nil, fmt.Errorf("unsupported PAK version %d (expected %d)", version, VersionV11)
	}

	indexOff := binary.LittleEndian.Uint64(footer[25:33])
	indexSize := binary.LittleEndian.Uint64(footer[33:41])

	methods := make([]string, 0, 5)
	for i := 0; i < 5; i++ {
		raw := footer[61+i*32 : 61+(i+1)*32]
		name := strings.TrimRight(string(raw), "\x00")
		if name != "" {
			methods = append(methods, name)
		}
	}

	primaryBuf := make([]byte, indexSize)
	if _, err := f.ReadAt(primaryBuf, int64(indexOff)); err != nil {
		_ = f.Close()
		return nil, fmt.Errorf("read primary index: %w", err)
	}
	pr := bytes.NewReader(primaryBuf)
	mountPoint, err := readFString(pr)
	if err != nil {
		_ = f.Close()
		return nil, fmt.Errorf("read mount point: %w", err)
	}
	var numEntries uint32
	var pathHashSeed uint64
	if err := binary.Read(pr, binary.LittleEndian, &numEntries); err != nil {
		_ = f.Close()
		return nil, err
	}
	if err := binary.Read(pr, binary.LittleEndian, &pathHashSeed); err != nil {
		_ = f.Close()
		return nil, err
	}

	var hasPHI uint32
	if err := binary.Read(pr, binary.LittleEndian, &hasPHI); err != nil {
		_ = f.Close()
		return nil, err
	}
	if hasPHI != 0 {
		if _, err := pr.Seek(8+8+20, io.SeekCurrent); err != nil {
			_ = f.Close()
			return nil, err
		}
	}

	var hasFDI uint32
	if err := binary.Read(pr, binary.LittleEndian, &hasFDI); err != nil {
		_ = f.Close()
		return nil, err
	}
	if hasFDI == 0 {
		_ = f.Close()
		return nil, errors.New("PAK V11 missing FullDirectoryIndex")
	}
	var fdiOff, fdiSize uint64
	if err := binary.Read(pr, binary.LittleEndian, &fdiOff); err != nil {
		_ = f.Close()
		return nil, err
	}
	if err := binary.Read(pr, binary.LittleEndian, &fdiSize); err != nil {
		_ = f.Close()
		return nil, err
	}
	if _, err := pr.Seek(20, io.SeekCurrent); err != nil { // skip hash
		_ = f.Close()
		return nil, err
	}

	var encodedSize uint32
	if err := binary.Read(pr, binary.LittleEndian, &encodedSize); err != nil {
		_ = f.Close()
		return nil, err
	}
	encodedBytes := make([]byte, encodedSize)
	if _, err := io.ReadFull(pr, encodedBytes); err != nil {
		_ = f.Close()
		return nil, fmt.Errorf("read encoded entries: %w", err)
	}

	fdiBuf := make([]byte, fdiSize)
	if _, err := f.ReadAt(fdiBuf, int64(fdiOff)); err != nil {
		_ = f.Close()
		return nil, fmt.Errorf("read full directory index: %w", err)
	}
	fr := bytes.NewReader(fdiBuf)
	var dirCount uint32
	if err := binary.Read(fr, binary.LittleEndian, &dirCount); err != nil {
		_ = f.Close()
		return nil, err
	}

	entries := make(map[string]Entry, numEntries)
	for i := uint32(0); i < dirCount; i++ {
		dirName, err := readFString(fr)
		if err != nil {
			_ = f.Close()
			return nil, err
		}
		var fileCount uint32
		if err := binary.Read(fr, binary.LittleEndian, &fileCount); err != nil {
			_ = f.Close()
			return nil, err
		}
		dirPrefix := strings.TrimPrefix(strings.ReplaceAll(dirName, "\\", "/"), "/")
		for j := uint32(0); j < fileCount; j++ {
			fileName, err := readFString(fr)
			if err != nil {
				_ = f.Close()
				return nil, err
			}
			var encOff int32
			if err := binary.Read(fr, binary.LittleEndian, &encOff); err != nil {
				_ = f.Close()
				return nil, err
			}
			if encOff < 0 || int(encOff) >= len(encodedBytes) {
				_ = f.Close()
				return nil, fmt.Errorf("invalid encoded offset %d for %s%s", encOff, dirPrefix, fileName)
			}
			entry, err := decodeEntry(encodedBytes[encOff:])
			if err != nil {
				_ = f.Close()
				return nil, fmt.Errorf("decode entry %s%s: %w", dirPrefix, fileName, err)
			}
			full := dirPrefix + fileName
			entry.Path = full
			entries[strings.ToLower(full)] = entry
		}
	}

	return &Reader{
		Path:               pakPath,
		MountPoint:         mountPoint,
		CompressionMethods: methods,
		Entries:            entries,
		file:               f,
	}, nil
}

func decodeEntry(b []byte) (Entry, error) {
	r := bytes.NewReader(b)
	var flags uint32
	if err := binary.Read(r, binary.LittleEndian, &flags); err != nil {
		return Entry{}, err
	}
	e := Entry{
		CompressionMethod: (flags >> 23) & 0x3F,
		Encrypted:         ((flags >> 22) & 1) != 0,
		BlockCount:        (flags >> 6) & 0xFFFF,
	}
	if (flags & (1 << 31)) != 0 {
		var v uint32
		if err := binary.Read(r, binary.LittleEndian, &v); err != nil {
			return e, err
		}
		e.Offset = uint64(v)
	} else {
		if err := binary.Read(r, binary.LittleEndian, &e.Offset); err != nil {
			return e, err
		}
	}
	if (flags & (1 << 30)) != 0 {
		var v uint32
		if err := binary.Read(r, binary.LittleEndian, &v); err != nil {
			return e, err
		}
		e.UncompressedSize = uint64(v)
	} else {
		if err := binary.Read(r, binary.LittleEndian, &e.UncompressedSize); err != nil {
			return e, err
		}
	}
	if e.CompressionMethod != 0 {
		if (flags & (1 << 29)) != 0 {
			var v uint32
			if err := binary.Read(r, binary.LittleEndian, &v); err != nil {
				return e, err
			}
			e.CompressedSize = uint64(v)
		} else {
			if err := binary.Read(r, binary.LittleEndian, &e.CompressedSize); err != nil {
				return e, err
			}
		}
	} else {
		e.CompressedSize = e.UncompressedSize
	}
	return e, nil
}

// Close closes the underlying PAK file.
func (r *Reader) Close() error {
	if r == nil || r.file == nil {
		return nil
	}
	err := r.file.Close()
	r.file = nil
	return err
}

// ReadEntry reads and returns the uncompressed bytes of e (case-insensitive lookup
// supported via Reader.Entries[strings.ToLower(path)]).
func (r *Reader) ReadEntry(e Entry) ([]byte, error) {
	if e.Encrypted {
		return nil, fmt.Errorf("entry %s is encrypted", e.Path)
	}
	// Read fixed inline header (53 bytes for uncompressed).
	var baseHdr [53]byte
	if _, err := r.file.ReadAt(baseHdr[:], int64(e.Offset)); err != nil {
		return nil, fmt.Errorf("read entry header %s: %w", e.Path, err)
	}
	method := binary.LittleEndian.Uint32(baseHdr[24:28])
	if method == 0 {
		out := make([]byte, e.UncompressedSize)
		if _, err := r.file.ReadAt(out, int64(e.Offset)+53); err != nil {
			return nil, fmt.Errorf("read uncompressed entry %s: %w", e.Path, err)
		}
		return out, nil
	}

	methodName := ""
	idx := int(method) - 1
	if idx >= 0 && idx < len(r.CompressionMethods) {
		methodName = r.CompressionMethods[idx]
	}
	if !strings.EqualFold(methodName, "Zlib") && !strings.EqualFold(methodName, "Oodle") {
		return nil, fmt.Errorf("unsupported compression method %d (%q) for %s", method, methodName, e.Path)
	}

	// Compressed header: block count (uint32) + blocks[] (start, end uint64).
	var blockCount uint32
	if err := binary.Read(bytes.NewReader(baseHdr[48:52]), binary.LittleEndian, &blockCount); err != nil {
		return nil, err
	}
	blocksBuf := make([]byte, int(blockCount)*16)
	if _, err := r.file.ReadAt(blocksBuf, int64(e.Offset)+52); err != nil {
		return nil, err
	}
	blockSize := uint32(0)
	var bsBuf [4]byte
	if _, err := r.file.ReadAt(bsBuf[:], int64(e.Offset)+52+int64(blockCount)*16+1); err == nil {
		blockSize = binary.LittleEndian.Uint32(bsBuf[:])
	}

	out := make([]byte, 0, e.UncompressedSize)
	remaining := e.UncompressedSize
	for i := uint32(0); i < blockCount; i++ {
		start := binary.LittleEndian.Uint64(blocksBuf[i*16 : i*16+8])
		end := binary.LittleEndian.Uint64(blocksBuf[i*16+8 : i*16+16])
		comp := make([]byte, end-start)
		if _, err := r.file.ReadAt(comp, int64(e.Offset+start)); err != nil {
			return nil, err
		}

		if strings.EqualFold(methodName, "Oodle") {
			want := remaining
			if blockSize > 0 && uint64(blockSize) < want {
				want = uint64(blockSize)
			}
			chunk, err := kraken.Decompress(comp, int(want))
			if err != nil {
				return nil, fmt.Errorf("kraken decompress %s block %d: %w", e.Path, i, err)
			}
			out = append(out, chunk...)
			remaining -= uint64(len(chunk))
			continue
		}

		zr, err := zlib.NewReader(bytes.NewReader(comp))
		if err != nil {
			return nil, err
		}
		chunk, err := io.ReadAll(zr)
		_ = zr.Close()
		if err != nil {
			return nil, err
		}
		out = append(out, chunk...)
		remaining -= uint64(len(chunk))
	}
	return out, nil
}
