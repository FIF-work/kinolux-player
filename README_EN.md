# Kinolux Player

English | [简体中文](README.md)

A minimalist Windows desktop video player built with Rust, `egui`, and `libmpv`.

## Highlights

- **Universal Formats**: Plays MKV, MP4, AVI, MOV, WebM, TS/M2TS, HEVC/AV1, FLAC/Opus, and network streams via `libmpv-2.dll`.
- **Full Subtitle Support**: Embedded and external ASS/SSA, SRT, WebVTT, MOV_TEXT, PGS, and VobSub with auto encoding detection, drag-and-drop, and dual subtitles.
- **Video & Audio**: Color and filter tuning, 8 built-in and custom GLSL shaders, 0%–200% volume boost, 10-band EQ, dual-track mixing, and device switching.
- **Playback & Library**: 0.1×–8.0× speed, frame stepping, A-B loop, playlist, bookmarks, resume playback, screenshots, live Stats HUD, and local media library.
- **NVIDIA Enhancements**: GPU smooth motion, Smooth Motion, RTX Video Super Resolution, and RTX Video HDR.
- **Multi-language UI**: System, 简体中文, and English with instant switching.

## Building from Source

Third-party binaries are not committed. Prepare them before building:

1. **Rust Toolchain**: MSVC or MinGW (keep the repo path or `CARGO_TARGET_DIR` ASCII-only when using MinGW).
2. **`libmpv-2.dll`**: Download from [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases) and place under `runtime/`.
3. **`ffmpeg.exe`** *(optional, for thumbnails & seekbar previews)*: Place under `runtime/` or add to `PATH`.

```powershell
# Check, test, build release, and sync to dist/
.\scripts\verify.ps1 -CopyToDist

# Or with cargo directly
cargo test
cargo build --release
```

## Running

Runs as `asInvoker` with no UAC prompt and full drag-and-drop support.

```powershell
.\dist\kinolux-player.exe "path\to\video.mkv"
.\dist\kinolux-player.exe "path\to\video.mkv" --tab ai --stats
```

## Default Shortcuts

| Key | Action |
|---|---|
| `Space` / `K` | Play / Pause |
| `←` / `→` (`Shift` long jump) | Seek Back / Forward |
| `↑` / `↓` / Wheel | Volume (0%–200%) |
| `M` | Mute |
| `F` / `Alt+Enter` / Double-click | Toggle Fullscreen |
| `PageUp` / `PageDown` | Previous / Next |
| `0`–`9` | Jump to 0%–90% |
| `[` / `]` / `Backspace` | Speed Down / Up / Reset 1× |
| `,` / `.` | Previous / Next Frame |
| `A` / `B` / `\` | Set A / Set B / Clear A-B Loop |
| `V` | Toggle Subtitles |
| `S` | Screenshot |
| `I` | Toggle Inspector |
| `L` | Playlist |
| `G` | Library |
| `H` | Toggle Bars (Manual fullscreen) |
| `Tab` | Stats HUD |
| `Ctrl+O` / `Ctrl+U` | Open File / Open URL |

## License

- Source code is licensed under the [MIT License](LICENSE).
- `libmpv-2.dll` and `ffmpeg.exe` follow their own upstream licenses (typically LGPL/GPL).
