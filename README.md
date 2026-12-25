# Discord Server
Join the Discord server to stay up to date on the future development of this patcher:
https://discord.gg/TVfn6xkBhB

# Important notes
- You have to own both Oblivion Remastered as well as the original German version of Oblivion
- Some voices are still in English. This will be improved in a future version
- Lipsync still uses the English version
- Further development of this mod will take place here on GitHub and mirrored to Nexus Mods: https://www.nexusmods.com/oblivionremastered/mods/1092

# Requirements
- Windows
- Oblivion Remastered and the original German version of Oblivion installed locally
- About 10 GB of free storage (`~3.5 GB` `.bsa` + `~6.1 GB` `.pak` at default `96k`)

# Audio settings
Optional, configurable in `config\settings.txt` or via CLI flags:

| Setting | CLI Flag | Default | Meaning |
| --- | --- | --- | --- |
| `OPUS_BITRATE` | `-bitrate` | `96k` | Opus target bitrate. Sources are 64 kbit/s mono MP3, so more bits only reduce generation loss (`64k` ≈ 3.9 GB, `96k` ≈ 6.1 GB, `128k` ≈ 7.6 GB) |
| `OPUS_GAIN_DB` | `-gain` | `-4.6` | Level correction. German Oblivion runs ~+4.75 dB louder than the Remaster while BNK volumes match English levels. Set to `0` to keep original loudness |
| — | `-complexity` | `3` | `libopus` complexity `0..10` (`3` = fast default, `10` = max analysis) |
| — | `-workers` | CPU count | Number of parallel encoding workers |
| — | `-encoder` | `libav` | Audio backend: `libav` (in-process, default) or `pipe` (requires `ffmpeg.exe` on `PATH`) |

# Build and installation steps
1. Run `Create-Mod.bat`
2. Enter the game paths when prompted and confirm with `Enter`
3. Wait (~1.5–2 minutes) for `patcher.exe` to stream & deduplicate all BSAs, encode & pack the `.pak`, and verify all BNK/WEM references
4. Confirm the install prompt at the end, or copy `Mod\Content\` into your Oblivion Remastered `Content\` directory
5. Enjoy Oblivion Remastered with German voices!

## Direct CLI usage (optional)
```powershell
$env:PATH = "$PWD\tools\sound2wem\ffmpeg-master-latest-win64-gpl-shared\bin;$env:PATH"
.\tools\voxmeld\patcher.exe -root . -phase all `
  -obre "D:\SteamLibrary\steamapps\common\Oblivion Remastered\OblivionRemastered\Content" `
  -orig "D:\SteamLibrary\steamapps\common\Oblivion\Data" `
  -out "Mod"
```
Available phases: `check`, `bsa`, `wem`, `pak`, `all`, `verify`, `diff-bsa`.
Additional path overrides: `-backup <dir>`, `-ignore-mismatch`, `-pak <file>`, `-baseline <dir>`.

# Open Source credits
The following open source software is used by this project. A big thank you to the original authors!
- FFmpeg: https://github.com/FFmpeg/FFmpeg
- ooz (reference for the pure-Rust Oodle Kraken decompressor): https://github.com/powzix/ooz
- BSArch (used for archive verification tests): https://github.com/TES5Edit/TES5Edit/tree/dev/Tools/BSArchive

The following tools also have been very useful during development of this mod:
- wwiser: https://github.com/bnnm/wwiser
- sound2wem: https://github.com/EternalLeo/sound2wem
- foobar2000: https://www.foobar2000.org/
- vgmstream: https://github.com/vgmstream/vgmstream
- hexer: https://gitlab.com/hexer/hexer
- ReadyOrNot UE5 modding guide: https://unofficial-modding-guide.com/posts/thebasics/#creating-a-pak-file
