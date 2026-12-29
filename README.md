# Discord Server
Join the Discord server to stay up to date on the future development of this patcher:
https://discord.gg/TVfn6xkBhB

# Important notes
- You have to own both Oblivion Remastered as well as the original German version of Oblivion
- Some voices are still in English. This will be improved in a future version
- Lipsync animations are generated automatically in Pure Rust from the original German `.lip` files into a UE 5.3 IoStore container (`.utoc`/`.ucas`/`.pak`)
- Further development of this mod will take place here on GitHub and mirrored to Nexus Mods: https://www.nexusmods.com/oblivionremastered/mods/1092

# Requirements
- Windows
- Oblivion Remastered and the original German version of Oblivion installed locally
- About 2.5 GB of free storage (`~80 MB` compact `.bsa` + `~1.5 GB` deduplicated `.pak` at default `64k` SWB VBR + `~0.6 GB` lipsync `.ucas`)

# Audio settings
Optional, configurable in `config\settings.txt` or via CLI flags:

| Setting | CLI Flag | Default | Meaning |
| --- | --- | --- | --- |
| `OPUS_BITRATE` | `-bitrate` | `64k` | Opus target bitrate (Superwideband 0–12 kHz, VBR + 4-byte silence frames + content-addressed `.pak` deduplication). Sources are 64 kbit/s mono MP3 with 99.6% energy below 12 kHz (`64k` VBR ≈ 1.5 GB, `72k` VBR ≈ 1.7 GB) |
| `OPUS_GAIN_DB` | `-gain` | `-4.6` | Level correction. German Oblivion runs ~+4.75 dB louder than the Remaster while BNK volumes match English levels. Set to `0` to keep original loudness |
| `GENERATE_LIPSYNC` | `-no-lipsync` | `true` | Generates German lipsync animations (`.utoc`/`.ucas`/`.pak`) directly from the original `.lip` files. Set to `false` or pass `-no-lipsync` to skip |
| — | `-workers` | CPU count | Number of parallel encoding workers |
| — | `-encoder` | `native` | Built-in 100% Safe Rust audio pipeline (in-tree MP3/Bink/WAV decoders, polyphase resampler, RFC 6716 CELT Opus encoder — no FFmpeg or external DLLs required) |

# Build and installation steps
1. Run `Create-Mod.bat`
2. Enter the game paths when prompted and confirm with `Enter`
3. Wait (~1.5–2 minutes) for `patcher.exe` to stream & deduplicate all BSAs, encode & pack the `.pak`, and verify all BNK/WEM references
4. Confirm the install prompt at the end, or copy `Mod\Content\` into your Oblivion Remastered `Content\` directory
5. Enjoy Oblivion Remastered with German voices!

## Direct CLI usage (optional)
```powershell
.\tools\voxmeld\patcher.exe -root . -phase all `
  -obre "D:\SteamLibrary\steamapps\common\Oblivion Remastered\OblivionRemastered\Content" `
  -orig "D:\SteamLibrary\steamapps\common\Oblivion\Data" `
  -out "Mod"
```
Available phases: `check`, `bsa`, `wem`, `pak`, `lipsync`, `all`, `verify`, `diff-bsa`.
Additional path overrides: `-backup <dir>`, `-ignore-mismatch`, `-no-lipsync`, `-no-dummy-bsa`, `-pak <file>`, `-baseline <dir>`.

# Open Source credits
The patcher is built in 100% Safe Rust (`#![forbid(unsafe_code)]`) with zero external dependencies. The following open source references were used for the in-tree implementations. A big thank you to the original authors!
- RFC 6716 / Xiph.Org Opus (reference for the in-tree CELT Opus encoder): https://github.com/xiph/opus
- minimp3 (CC0 reference for the in-tree MP3 decoder): https://github.com/lieff/minimp3
- FFmpeg (reference for the in-tree Bink Audio decoder): https://github.com/FFmpeg/FFmpeg
- ooz (reference for the in-tree Oodle Kraken decompressor): https://github.com/powzix/ooz
- BSArch (used for archive verification tests): https://github.com/TES5Edit/TES5Edit/tree/dev/Tools/BSArchive

The following tools also have been very useful during development of this mod:
- wwiser: https://github.com/bnnm/wwiser
- sound2wem: https://github.com/EternalLeo/sound2wem
- foobar2000: https://www.foobar2000.org/
- vgmstream: https://github.com/vgmstream/vgmstream
- hexer: https://gitlab.com/hexer/hexer
- ReadyOrNot UE5 modding guide: https://unofficial-modding-guide.com/posts/thebasics/#creating-a-pak-file
