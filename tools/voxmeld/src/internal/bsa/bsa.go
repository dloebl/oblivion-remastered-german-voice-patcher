package bsa

import (
	"bufio"
	"bytes"
	"compress/zlib"
	"crypto/sha256"
	"encoding/binary"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"unicode/utf8"
)

const (
	// Magic header for Bethesda BSA archives.
	Magic = "BSA\x00"
	// VersionTES4 is the Oblivion BSA format version (103).
	VersionTES4 = 103
	// HeaderSize is always 36 bytes for TES4 BSAs.
	HeaderSize = 36

	FlagIncludeDirNames  uint32 = 0x0001
	FlagIncludeFileNames uint32 = 0x0002
	FlagCompressed       uint32 = 0x0004
	FlagEmbedFileNames   uint32 = 0x0100

	// SizeToggleCompress toggles compression relative to ArchiveFlags & FlagCompressed.
	SizeToggleCompress uint32 = 0x40000000
	SizeMask           uint32 = 0x3FFFFFFF
)

// Header represents the 36-byte TES4 BSA header.
type Header struct {
	Version               uint32
	Offset                uint32
	ArchiveFlags          uint32
	FolderCount           uint32
	FileCount             uint32
	TotalFolderNameLength uint32
	TotalFileNameLength   uint32
	FileFlags             uint32
}

// Entry describes a single file indexed inside a TES4 BSA archive.
type Entry struct {
	Folder     string // backslash-separated, as stored in archive
	Name       string // filename, as stored in archive
	Path       string // normalized lowercase forward-slash path: "folder/name"
	FolderHash uint64
	FileHash   uint64
	Offset     uint32
	RawSize    uint32 // includes FlagToggleCompress bit if set
}

// DataSize returns the number of stored bytes at Offset in the archive.
func (e Entry) DataSize() uint32 {
	return e.RawSize & SizeMask
}

// IsCompressed reports whether this entry is zlib-compressed given the archive header flags.
func (e Entry) IsCompressed(archiveFlags uint32) bool {
	archComp := (archiveFlags & FlagCompressed) != 0
	toggled := (e.RawSize & SizeToggleCompress) != 0
	return archComp != toggled
}

// Folder describes a folder record and its entries.
type Folder struct {
	Name    string
	Hash    uint64
	Entries []Entry
}

// Reader provides random-access, on-demand reading from a TES4 BSA archive
// without extracting files to disk.
type Reader struct {
	Path    string
	Header  Header
	Folders []Folder
	ByPath  map[string]Entry

	file *os.File
}

// Open opens a TES4 BSA archive and reads only its index (header, folder records,
// file records, and filename block). File payloads remain on disk until ReadEntry is called.
func Open(path string) (*Reader, error) {
	f, err := os.Open(path)
	if err != nil {
		return nil, err
	}

	r, err := parseIndex(f, path)
	if err != nil {
		f.Close()
		return nil, err
	}
	return r, nil
}

// Close closes the underlying archive file.
func (r *Reader) Close() error {
	if r == nil || r.file == nil {
		return nil
	}
	err := r.file.Close()
	r.file = nil
	return err
}

func parseIndex(f *os.File, path string) (*Reader, error) {
	var hdrBuf [HeaderSize]byte
	if _, err := io.ReadFull(f, hdrBuf[:]); err != nil {
		return nil, fmt.Errorf("read BSA header %s: %w", path, err)
	}
	if string(hdrBuf[0:4]) != Magic {
		return nil, fmt.Errorf("invalid BSA magic in %s: %q", path, string(hdrBuf[0:4]))
	}
	hdr := Header{
		Version:               binary.LittleEndian.Uint32(hdrBuf[4:8]),
		Offset:                binary.LittleEndian.Uint32(hdrBuf[8:12]),
		ArchiveFlags:          binary.LittleEndian.Uint32(hdrBuf[12:16]),
		FolderCount:           binary.LittleEndian.Uint32(hdrBuf[16:20]),
		FileCount:             binary.LittleEndian.Uint32(hdrBuf[20:24]),
		TotalFolderNameLength: binary.LittleEndian.Uint32(hdrBuf[24:28]),
		TotalFileNameLength:   binary.LittleEndian.Uint32(hdrBuf[28:32]),
		FileFlags:             binary.LittleEndian.Uint32(hdrBuf[32:36]),
	}
	if hdr.Version != VersionTES4 {
		return nil, fmt.Errorf("unsupported BSA version %d in %s (expected TES4=%d)", hdr.Version, path, VersionTES4)
	}

	// Read folder records (16 bytes each).
	type rawFolderRec struct {
		hash   uint64
		count  uint32
		offset uint32
	}
	if _, err := f.Seek(int64(hdr.Offset), io.SeekStart); err != nil {
		return nil, fmt.Errorf("seek folder records: %w", err)
	}
	folderRecs := make([]rawFolderRec, hdr.FolderCount)
	var recBuf [16]byte
	for i := range folderRecs {
		if _, err := io.ReadFull(f, recBuf[:]); err != nil {
			return nil, fmt.Errorf("read folder record %d: %w", i, err)
		}
		folderRecs[i] = rawFolderRec{
			hash:   binary.LittleEndian.Uint64(recBuf[0:8]),
			count:  binary.LittleEndian.Uint32(recBuf[8:12]),
			offset: binary.LittleEndian.Uint32(recBuf[12:16]),
		}
	}

	// Read folder names + file records.
	type rawFileRec struct {
		hash    uint64
		rawSize uint32
		offset  uint32
	}
	folders := make([]Folder, hdr.FolderCount)
	rawFiles := make([][]rawFileRec, hdr.FolderCount)
	includeDirNames := (hdr.ArchiveFlags & FlagIncludeDirNames) != 0

	for i, frec := range folderRecs {
		targetOff := int64(frec.offset) - int64(hdr.TotalFileNameLength)
		if targetOff < 0 {
			return nil, fmt.Errorf("invalid folder record offset %d in %s", frec.offset, path)
		}
		if _, err := f.Seek(targetOff, io.SeekStart); err != nil {
			return nil, fmt.Errorf("seek folder %d block: %w", i, err)
		}
		folderName := ""
		if includeDirNames {
			var lenByte [1]byte
			if _, err := io.ReadFull(f, lenByte[:]); err != nil {
				return nil, fmt.Errorf("read folder %d name length: %w", i, err)
			}
			nameBuf := make([]byte, lenByte[0])
			if _, err := io.ReadFull(f, nameBuf); err != nil {
				return nil, fmt.Errorf("read folder %d name: %w", i, err)
			}
			folderName = decodeBSAName(nameBuf)
		}
		folders[i] = Folder{
			Name:    folderName,
			Hash:    frec.hash,
			Entries: make([]Entry, frec.count),
		}
		files := make([]rawFileRec, frec.count)
		for j := range files {
			if _, err := io.ReadFull(f, recBuf[:]); err != nil {
				return nil, fmt.Errorf("read file record %d/%d: %w", i, j, err)
			}
			files[j] = rawFileRec{
				hash:    binary.LittleEndian.Uint64(recBuf[0:8]),
				rawSize: binary.LittleEndian.Uint32(recBuf[8:12]),
				offset:  binary.LittleEndian.Uint32(recBuf[12:16]),
			}
		}
		rawFiles[i] = files
	}

	// Read filename block immediately following the last file record.
	var fileNames []string
	if (hdr.ArchiveFlags & FlagIncludeFileNames) != 0 {
		nameBlock := make([]byte, hdr.TotalFileNameLength)
		if _, err := io.ReadFull(f, nameBlock); err != nil {
			return nil, fmt.Errorf("read filename block: %w", err)
		}
		fileNames = splitNullStrings(nameBlock, int(hdr.FileCount))
	}

	byPath := make(map[string]Entry, hdr.FileCount)
	nameIdx := 0
	for i := range folders {
		fFolder := folders[i].Name
		normFolder := strings.ToLower(strings.ReplaceAll(fFolder, "\\", "/"))
		for j, rf := range rawFiles[i] {
			fname := ""
			if nameIdx < len(fileNames) {
				fname = fileNames[nameIdx]
				nameIdx++
			}
			fullPath := strings.ToLower(fname)
			if normFolder != "" {
				fullPath = normFolder + "/" + fullPath
			}
			entry := Entry{
				Folder:     fFolder,
				Name:       fname,
				Path:       fullPath,
				FolderHash: folders[i].Hash,
				FileHash:   rf.hash,
				Offset:     rf.offset,
				RawSize:    rf.rawSize,
			}
			folders[i].Entries[j] = entry
			byPath[fullPath] = entry
		}
	}

	return &Reader{
		Path:    path,
		Header:  hdr,
		Folders: folders,
		ByPath:  byPath,
		file:    f,
	}, nil
}

// decodeBSAName decodes a null-terminated TES4 BSA name.
// TES4 archives use single-byte Windows-1252 / ISO-8859-1 (e.g. 0xFC for 'ü'
// in "dunkler verführer"), which is converted to valid UTF-8 so lookups against
// UTF-8 mapping tables match.
func decodeBSAName(raw []byte) string {
	s := strings.TrimRight(string(raw), "\x00")
	if utf8.ValidString(s) {
		return s
	}
	var b strings.Builder
	b.Grow(len(s) + 8)
	for i := 0; i < len(s); i++ {
		b.WriteRune(rune(s[i]))
	}
	return b.String()
}

func splitNullStrings(block []byte, expected int) []string {
	out := make([]string, 0, expected)
	start := 0
	for i, b := range block {
		if b == 0 {
			out = append(out, decodeBSAName(block[start:i]))
			start = i + 1
			if expected > 0 && len(out) == expected {
				break
			}
		}
	}
	return out
}

// ReadRawEntry reads the exact stored bytes at entry.Offset (without stripping
// embedded filename prefix or decompressing).
func (r *Reader) ReadRawEntry(e Entry) ([]byte, error) {
	buf := make([]byte, e.DataSize())
	n, err := r.file.ReadAt(buf, int64(e.Offset))
	if err != nil && !errors.Is(err, io.EOF) {
		return nil, fmt.Errorf("read raw entry %s: %w", e.Path, err)
	}
	if uint32(n) != e.DataSize() {
		return nil, fmt.Errorf("short read for %s: got %d, want %d", e.Path, n, e.DataSize())
	}
	return buf, nil
}

// ReadEntry returns the uncompressed payload bytes for entry e, stripping any
// embedded filename prefix if FlagEmbedFileNames is set.
func (r *Reader) ReadEntry(e Entry) ([]byte, error) {
	raw, err := r.ReadRawEntry(e)
	if err != nil {
		return nil, err
	}
	return DecodeEntryData(raw, r.Header.ArchiveFlags, e.RawSize)
}

// DecodeEntryData inflates zlib data if compressed.
// Note: TES4 (Oblivion v103) does NOT embed filenames inside file payloads;
// bit 0x0100 in ArchiveFlags is ignored by Oblivion v103 (embedded filenames
// were introduced in v104 / Fallout 3 & Skyrim).
func DecodeEntryData(raw []byte, archiveFlags, rawSize uint32) ([]byte, error) {
	data := raw

	archComp := (archiveFlags & FlagCompressed) != 0
	toggled := (rawSize & SizeToggleCompress) != 0
	if archComp == toggled {
		return data, nil
	}

	if len(data) < 4 {
		return nil, errors.New("compressed entry missing 4-byte uncompressed size")
	}
	uncompressedSize := binary.LittleEndian.Uint32(data[0:4])
	zr, err := zlib.NewReader(bytes.NewReader(data[4:]))
	if err != nil {
		return nil, fmt.Errorf("zlib open: %w", err)
	}
	defer zr.Close()

	out := make([]byte, uncompressedSize)
	if _, err := io.ReadFull(zr, out); err != nil {
		return nil, fmt.Errorf("zlib read: %w", err)
	}
	return out, nil
}

// Paths returns all normalized paths indexed in this archive.
func (r *Reader) Paths() []string {
	out := make([]string, 0, len(r.ByPath))
	for _, fld := range r.Folders {
		for _, e := range fld.Entries {
			out = append(out, e.Path)
		}
	}
	return out
}

// PatchStats summarizes a streaming PatchCopy operation.
type PatchStats struct {
	TotalFiles     int
	ReplacedFiles  int
	CopiedRawFiles int
	DedupFiles     int
	BytesSaved     int64
	BytesWritten   int64
}

// ReplaceFunc is called for every entry in src.
// If it returns (data, true, nil), data replaces the file payload in dst.
// If it returns (nil, false, nil), the original raw payload is copied 1:1.
type ReplaceFunc func(e Entry) (newData []byte, replace bool, err error)

// PatchCopy streams src into a new TES4 BSA at dstPath without unpacking to disk.
// Unchanged entries are copied raw 1:1 (preserving exact compression and bytes).
// Replaced entries are encoded according to src's archive flags (embedded filename
// and compression). The caller should pass a nil replaceFn to perform an exact copy.
func PatchCopy(src *Reader, dstPath string, replaceFn ReplaceFunc) (PatchStats, error) {
	var stats PatchStats
	if err := os.MkdirAll(filepath.Dir(dstPath), 0o755); err != nil {
		return stats, err
	}
	dst, err := os.Create(dstPath)
	if err != nil {
		return stats, err
	}
	defer dst.Close()

	hdr := src.Header
	folderCount := len(src.Folders)

	// Calculate layout sizes exactly matching TES4 spec.
	includeDirNames := (hdr.ArchiveFlags & FlagIncludeDirNames) != 0
	includeFileNames := (hdr.ArchiveFlags & FlagIncludeFileNames) != 0

	folderRecordOffsets := make([]uint32, folderCount)
	fileRecordTableOffsets := make([]int64, folderCount)
	cur := int64(HeaderSize) + int64(folderCount)*16

	for i, fld := range src.Folders {
		// TES4 quirk: folder record offset is stored as (actualOffset + TotalFileNameLength).
		folderRecordOffsets[i] = uint32(cur) + hdr.TotalFileNameLength
		if includeDirNames {
			cur += 1 + int64(len(fld.Name)+1)
		}
		fileRecordTableOffsets[i] = cur
		cur += int64(len(fld.Entries)) * 16
	}
	nameBlockOffset := cur
	dataStartOffset := nameBlockOffset + int64(hdr.TotalFileNameLength)

	// Write header placeholder (will be finalized at the end).
	if err := writeHeader(dst, hdr); err != nil {
		return stats, err
	}
	// Write folder records.
	var recBuf [16]byte
	for i, fld := range src.Folders {
		binary.LittleEndian.PutUint64(recBuf[0:8], fld.Hash)
		binary.LittleEndian.PutUint32(recBuf[8:12], uint32(len(fld.Entries)))
		binary.LittleEndian.PutUint32(recBuf[12:16], folderRecordOffsets[i])
		if _, err := dst.Write(recBuf[:]); err != nil {
			return stats, err
		}
	}
	// Write folder names + file record placeholders.
	zeroRec := make([]byte, 16)
	for _, fld := range src.Folders {
		if includeDirNames {
			nameWithNull := fld.Name + "\x00"
			if _, err := dst.Write([]byte{byte(len(nameWithNull))}); err != nil {
				return stats, err
			}
			if _, err := dst.WriteString(nameWithNull); err != nil {
				return stats, err
			}
		}
		for range fld.Entries {
			if _, err := dst.Write(zeroRec); err != nil {
				return stats, err
			}
		}
	}
	// Write filename block.
	if includeFileNames {
		bw := bufio.NewWriter(dst)
		for _, fld := range src.Folders {
			for _, e := range fld.Entries {
				if _, err := bw.WriteString(e.Name); err != nil {
					return stats, err
				}
				if err := bw.WriteByte(0); err != nil {
					return stats, err
				}
			}
		}
		if err := bw.Flush(); err != nil {
			return stats, err
		}
	}

	// Stream file payloads sequentially with content deduplication (equivalent to BSArch -share).
	type sharedLoc struct {
		offset  uint32
		rawSize uint32
	}
	const maxDedupSize = 8 * 1024 * 1024
	seen := make(map[[32]byte]sharedLoc, src.Header.FileCount)

	dataCursor := dataStartOffset
	updatedEntries := make([][]Entry, folderCount)
	copyBuf := make([]byte, 64*1024)

	for i, fld := range src.Folders {
		updatedEntries[i] = make([]Entry, len(fld.Entries))
		for j, e := range fld.Entries {
			stats.TotalFiles++

			var (
				newData []byte
				replace bool
			)
			if replaceFn != nil {
				newData, replace, err = replaceFn(e)
				if err != nil {
					return stats, fmt.Errorf("replaceFn %s: %w", e.Path, err)
				}
			}

			var (
				outOffset  uint32
				outRawSize uint32
			)
			if replace {
				encoded, rawSize, err := EncodeEntryData(e.Folder, e.Name, newData, hdr.ArchiveFlags, e.IsCompressed(hdr.ArchiveFlags))
				if err != nil {
					return stats, fmt.Errorf("encode %s: %w", e.Path, err)
				}
				if len(encoded) <= maxDedupSize {
					sum := sha256.Sum256(encoded)
					if loc, ok := seen[sum]; ok && loc.rawSize == rawSize {
						outOffset = loc.offset
						outRawSize = loc.rawSize
						stats.DedupFiles++
						stats.BytesSaved += int64(len(encoded))
					} else {
						outOffset = uint32(dataCursor)
						outRawSize = rawSize
						if _, err := dst.Write(encoded); err != nil {
							return stats, err
						}
						dataCursor += int64(len(encoded))
						seen[sum] = sharedLoc{offset: outOffset, rawSize: outRawSize}
					}
				} else {
					outOffset = uint32(dataCursor)
					outRawSize = rawSize
					if _, err := dst.Write(encoded); err != nil {
						return stats, err
					}
					dataCursor += int64(len(encoded))
				}
				stats.ReplacedFiles++
			} else {
				n := int64(e.DataSize())
				if n <= maxDedupSize {
					raw := make([]byte, n)
					if _, err := src.file.ReadAt(raw, int64(e.Offset)); err != nil && !errors.Is(err, io.EOF) {
						return stats, fmt.Errorf("read raw %s: %w", e.Path, err)
					}
					sum := sha256.Sum256(raw)
					if loc, ok := seen[sum]; ok && loc.rawSize == e.RawSize {
						outOffset = loc.offset
						outRawSize = loc.rawSize
						stats.DedupFiles++
						stats.BytesSaved += n
					} else {
						outOffset = uint32(dataCursor)
						outRawSize = e.RawSize
						if _, err := dst.Write(raw); err != nil {
							return stats, fmt.Errorf("write raw %s: %w", e.Path, err)
						}
						dataCursor += n
						seen[sum] = sharedLoc{offset: outOffset, rawSize: outRawSize}
					}
				} else {
					outOffset = uint32(dataCursor)
					outRawSize = e.RawSize
					sr := io.NewSectionReader(src.file, int64(e.Offset), n)
					written, err := io.CopyBuffer(dst, sr, copyBuf)
					if err != nil {
						return stats, fmt.Errorf("copy raw %s: %w", e.Path, err)
					}
					dataCursor += written
				}
				stats.CopiedRawFiles++
			}

			updated := e
			updated.Offset = outOffset
			updated.RawSize = outRawSize
			updatedEntries[i][j] = updated
		}
	}

	// Seek back and write updated file records with final offsets and sizes.
	for i := range src.Folders {
		if _, err := dst.Seek(fileRecordTableOffsets[i], io.SeekStart); err != nil {
			return stats, err
		}
		for _, e := range updatedEntries[i] {
			binary.LittleEndian.PutUint64(recBuf[0:8], e.FileHash)
			binary.LittleEndian.PutUint32(recBuf[8:12], e.RawSize)
			binary.LittleEndian.PutUint32(recBuf[12:16], e.Offset)
			if _, err := dst.Write(recBuf[:]); err != nil {
				return stats, err
			}
		}
	}

	stats.BytesWritten = dataCursor
	return stats, nil
}

// EncodeEntryData encodes a file payload according to archiveFlags and desired
// compressed state (no embedded filenames in TES4 v103).
func EncodeEntryData(folder, name string, payload []byte, archiveFlags uint32, compressed bool) (encoded []byte, rawSize uint32, err error) {
	if compressed {
		var zbuf bytes.Buffer
		var lenBuf [4]byte
		binary.LittleEndian.PutUint32(lenBuf[:], uint32(len(payload)))
		zbuf.Write(lenBuf[:])
		zw := zlib.NewWriter(&zbuf)
		if _, err := zw.Write(payload); err != nil {
			return nil, 0, err
		}
		if err := zw.Close(); err != nil {
			return nil, 0, err
		}
		encoded = zbuf.Bytes()
	} else {
		encoded = payload
	}

	rawSize = uint32(len(encoded))
	if uint64(len(encoded)) > uint64(SizeMask) {
		return nil, 0, fmt.Errorf("entry too large: %d bytes", len(encoded))
	}
	archComp := (archiveFlags & FlagCompressed) != 0
	if compressed != archComp {
		rawSize |= SizeToggleCompress
	}
	return encoded, rawSize, nil
}

func writeHeader(w io.Writer, hdr Header) error {
	var buf [HeaderSize]byte
	copy(buf[0:4], Magic)
	binary.LittleEndian.PutUint32(buf[4:8], hdr.Version)
	binary.LittleEndian.PutUint32(buf[8:12], hdr.Offset)
	binary.LittleEndian.PutUint32(buf[12:16], hdr.ArchiveFlags)
	binary.LittleEndian.PutUint32(buf[16:20], hdr.FolderCount)
	binary.LittleEndian.PutUint32(buf[20:24], hdr.FileCount)
	binary.LittleEndian.PutUint32(buf[24:28], hdr.TotalFolderNameLength)
	binary.LittleEndian.PutUint32(buf[28:32], hdr.TotalFileNameLength)
	binary.LittleEndian.PutUint32(buf[32:36], hdr.FileFlags)
	_, err := w.Write(buf[:])
	return err
}

// HashManifest computes a map of normalized path -> hex SHA-256 of the decoded bytes
// for every file in the archive.
func (r *Reader) HashManifest() (map[string]string, error) {
	manifest := make(map[string]string, len(r.ByPath))
	for _, fld := range r.Folders {
		for _, e := range fld.Entries {
			data, err := r.ReadEntry(e)
			if err != nil {
				return nil, fmt.Errorf("hash %s: %w", e.Path, err)
			}
			sum := sha256.Sum256(data)
			manifest[e.Path] = hex.EncodeToString(sum[:])
		}
	}
	return manifest, nil
}

// ArchiveSet indexes multiple TES4 BSA readers for unified on-demand lookups.
type ArchiveSet struct {
	Readers []*Reader
	index   map[string]*Reader
}

// OpenSet opens all given BSA paths and builds a combined path lookup index.
func OpenSet(paths []string) (*ArchiveSet, error) {
	s := &ArchiveSet{
		Readers: make([]*Reader, 0, len(paths)),
		index:   make(map[string]*Reader),
	}
	for _, p := range paths {
		r, err := Open(p)
		if err != nil {
			s.Close()
			return nil, err
		}
		s.Readers = append(s.Readers, r)
		for k := range r.ByPath {
			s.index[k] = r
		}
	}
	return s, nil
}

// Close closes all underlying readers.
func (s *ArchiveSet) Close() {
	for _, r := range s.Readers {
		_ = r.Close()
	}
	s.Readers = nil
	s.index = nil
}

// AllPaths returns every normalized path across all archives in the set.
func (s *ArchiveSet) AllPaths() []string {
	out := make([]string, 0, len(s.index))
	for _, r := range s.Readers {
		for _, fld := range r.Folders {
			for _, e := range fld.Entries {
				out = append(out, e.Path)
			}
		}
	}
	return out
}

// ReadFile reads the decoded bytes for normPath from whichever archive owns it.
func (s *ArchiveSet) ReadFile(normPath string) ([]byte, bool, error) {
	r, ok := s.index[strings.ToLower(strings.ReplaceAll(normPath, "\\", "/"))]
	if !ok {
		return nil, false, nil
	}
	e := r.ByPath[strings.ToLower(strings.ReplaceAll(normPath, "\\", "/"))]
	data, err := r.ReadEntry(e)
	return data, true, err
}
