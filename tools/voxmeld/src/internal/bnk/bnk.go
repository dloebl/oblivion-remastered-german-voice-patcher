package bnk

import (
	"bytes"
	"encoding/binary"
	"errors"
	"fmt"
	"path/filepath"
	"strings"
)

// Wwise codec identifiers as they appear in Oblivion Remastered BNKs,
// preceded by 0x01 0x00.
var (
	CodecOpus   = []byte{0x01, 0x00, 0x14, 0x00}
	CodecPCM    = []byte{0x01, 0x00, 0x01, 0x00}
	CodecVorbis = []byte{0x01, 0x00, 0x04, 0x00}
)

// Candidate describes a potential BNK lookup target for a German audio file.
type Candidate struct {
	BaseName     string // e.g. "argonian_m_hello_0001_1" or "scripted_intro_play"
	PrimaryPath  string // e.g. "Content/WwiseAudio/Event/English(US)/Play_argonian_m_hello_0001_1.bnk"
	FallbackPath string // e.g. "Content/WwiseAudio/Event/English(US)/Play_argonian_m_hello_0001_1_sid.bnk"
	IsVideo      bool
}

// ExpandTargets produces all BNK lookup candidates for a flattened audio name
// such as "argonian_m_hello_0001_1.mp3" or "scripted_intro_play.bik", matching
// voxmeld's race and voice-variant fanout rules.
func ExpandTargets(audioName string) []Candidate {
	base := strings.TrimSuffix(filepath.Base(audioName), filepath.Ext(audioName))
	comps := strings.Split(base, "_")
	if len(comps) < 3 {
		return nil
	}

	if comps[0] == "scripted" {
		return []Candidate{
			{
				BaseName:    base,
				PrimaryPath: "Content/WwiseAudio/Event/" + base + ".bnk",
				IsVideo:     true,
			},
		}
	}

	raceComb := comps[0]
	variantComp := comps[1]
	restStart := 2
	// Handle race names containing an underscore (e.g. high_elf, dark_seducer, golden_saint).
	if comps[1] != "f" && comps[1] != "m" {
		if len(comps) < 4 {
			return nil
		}
		raceComb += "_" + comps[1]
		variantComp = comps[2]
		restStart = 3
	}
	restComp := strings.Join(comps[restStart:], "_")

	races := []string{raceComb}
	switch raceComb {
	case "argonian":
		races = append(races, "khajiit")
	case "high_elf":
		races = append(races, "dark_elf", "wood_elf")
	case "imperial":
		races = append(races, "breton")
	case "nord":
		races = append(races, "orc")
	}

	variants := []string{"", "altvoice", "beggar"}
	out := make([]Candidate, 0, len(races)*len(variants))
	for _, race := range races {
		for _, v := range variants {
			name := race + "_" + variantComp + "_"
			if v != "" {
				name += v + "_"
			}
			name += restComp
			out = append(out, Candidate{
				BaseName:     name,
				PrimaryPath:  "Content/WwiseAudio/Event/English(US)/Play_" + name + ".bnk",
				FallbackPath: "Content/WwiseAudio/Event/English(US)/Play_" + name + "_sid.bnk",
				IsVideo:      false,
			})
		}
	}
	return out
}

// MediaOutPath returns the relative PAK path for a media .wem file.
func MediaOutPath(mediaID uint32, isVideo bool) string {
	if isVideo {
		return fmt.Sprintf("Content/WwiseAudio/Media/%d.wem", mediaID)
	}
	return fmt.Sprintf("Content/WwiseAudio/Media/English(US)/%d.wem", mediaID)
}

// Patch updates a BNK buffer in memory: sets the codec field to OPUS (0x01 0x00 0x14 0x00)
// and updates the referenced media file size to wemSize.
// Returns a newly allocated patched copy and the referenced mediaID.
func Patch(bnk []byte, wemSize uint32) ([]byte, uint32, error) {
	pos := findCodecOffset(bnk)
	if pos == -1 {
		return nil, 0, errors.New("codec pattern not found in BNK")
	}
	if pos+13 > len(bnk) {
		return nil, 0, errors.New("BNK truncated at media size field")
	}

	out := make([]byte, len(bnk))
	copy(out, bnk)

	mediaID := binary.LittleEndian.Uint32(out[pos+5 : pos+9])
	copy(out[pos:pos+4], CodecOpus)
	binary.LittleEndian.PutUint32(out[pos+9:pos+13], wemSize)
	return out, mediaID, nil
}

// ReadReference reads the codec, mediaID, and embedded fileSize from a BNK buffer.
func ReadReference(bnk []byte) (codec []byte, mediaID uint32, fileSize uint32, err error) {
	pos := findCodecOffset(bnk)
	if pos == -1 {
		return nil, 0, 0, errors.New("codec pattern not found in BNK")
	}
	if pos+13 > len(bnk) {
		return nil, 0, 0, errors.New("BNK truncated at media size field")
	}
	codec = make([]byte, 4)
	copy(codec, bnk[pos:pos+4])
	mediaID = binary.LittleEndian.Uint32(bnk[pos+5 : pos+9])
	fileSize = binary.LittleEndian.Uint32(bnk[pos+9 : pos+13])
	return codec, mediaID, fileSize, nil
}

func findCodecOffset(bnk []byte) int {
	for _, pat := range [][]byte{CodecOpus, CodecPCM, CodecVorbis} {
		if pos := bytes.Index(bnk, pat); pos != -1 {
			return pos
		}
	}
	return -1
}
