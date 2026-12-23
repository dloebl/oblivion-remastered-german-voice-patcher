package bsa

import "strings"

// HashFolder computes the standard TES4 (Oblivion v103) folder name hash.
func HashFolder(folderPath string) uint64 {
	s := strings.ToLower(strings.ReplaceAll(folderPath, "/", "\\"))
	s = strings.Trim(s, "\\")
	return hashPair(s, "")
}

// HashFile computes the standard TES4 (Oblivion v103) file name hash.
func HashFile(fileName string) uint64 {
	s := strings.ToLower(fileName)
	ext := ""
	if idx := strings.LastIndexByte(s, '.'); idx >= 0 {
		ext = s[idx:]
		s = s[:idx]
	}
	return hashPair(s, ext)
}

func hashPair(s, ext string) uint64 {
	var hash1 uint32
	if len(s) > 0 {
		hash1 = uint32(s[len(s)-1])
		if len(s) > 2 {
			hash1 |= uint32(s[len(s)-2]) << 8
		}
		hash1 |= uint32(len(s)) << 16
		hash1 |= uint32(s[0]) << 24
	}
	switch ext {
	case ".kf":
		hash1 |= 0x80
	case ".nif":
		hash1 |= 0x8000
	case ".dds":
		hash1 |= 0x8080
	case ".wav":
		hash1 |= 0x80000000
	}

	var hash2 uint32
	for i := 1; i < len(s)-2; i++ {
		hash2 = hash2*0x1003F + uint32(s[i])
	}
	var hash3 uint32
	for i := 0; i < len(ext); i++ {
		hash3 = hash3*0x1003F + uint32(ext[i])
	}
	hash2 += hash3

	return (uint64(hash2) << 32) | uint64(hash1)
}
