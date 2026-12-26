# Kinolux Player

[English](README_EN.md) | 简体中文

基于 Rust + `egui` + `libmpv` 的极简 Windows 桌面视频播放器。

## 核心特性

- **全格式解码**：通过 `libmpv-2.dll` 支持 MKV、MP4、AVI、MOV、WebM、TS/M2TS、HEVC/AV1、FLAC/Opus 等本地格式与网络流。
- **全字幕支持**：支持 ASS/SSA、SRT、WebVTT、MOV_TEXT、PGS、VobSub 等内嵌与外挂字幕，自动识别编码、支持拖放挂载与双语同屏。
- **画质与音频**：提供色彩与滤镜调节、8 个内置及自定义 GLSL 着色器、0%–200% 音量增益、10 段均衡器、双音轨混音与设备切换。
- **播放与管理**：支持 0.1×–8.0× 倍速、逐帧步进、A-B 循环、播放列表、书签、断点续播、截图、实时参数 HUD 与本地影视厅。
- **NVIDIA 增强**：支持 GPU 平滑补帧、Smooth Motion、RTX Video Super Resolution 与 RTX Video HDR。
- **多语言界面**：支持跟随系统、简体中文与 English 即时切换。

## 从源码构建

仓库不包含第三方二进制，编译前请自行准备：

1. **Rust 工具链**：MSVC 或 MinGW（使用 MinGW 时请保持仓库或 `CARGO_TARGET_DIR` 为纯 ASCII 路径）。
2. **`libmpv-2.dll`**：从 [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases) 下载放入 `runtime/`。
3. **`ffmpeg.exe`**（可选，用于封面与进度条预览）：放入 `runtime/` 或加入 `PATH`。

```powershell
# 检查、测试并构建发布包到 dist/
.\scripts\verify.ps1 -CopyToDist

# 或直接使用 cargo
cargo test
cargo build --release
```

## 运行

默认以 `asInvoker` 运行，不弹 UAC，支持直接拖入视频、文件夹与字幕。

```powershell
.\dist\kinolux-player.exe "path\to\video.mkv"
.\dist\kinolux-player.exe "path\to\video.mkv" --tab ai --stats
```

## 常用快捷键

| 按键 | 功能 |
|---|---|
| `Space` / `K` | 播放 / 暂停 |
| `←` / `→`（`Shift` 长跳） | 后退 / 快进 |
| `↑` / `↓` / 滚轮 | 音量（0%–200%） |
| `M` | 静音 |
| `F` / `Alt+Enter` / 双击画面 | 切换全屏 |
| `PageUp` / `PageDown` | 上一个 / 下一个 |
| `0`–`9` | 按 0%–90% 跳转 |
| `[` / `]` / `Backspace` | 减速 / 加速 / 恢复 1× |
| `,` / `.` | 上一帧 / 下一帧 |
| `A` / `B` / `\` | 设 A 点 / 设 B 点 / 清除 A-B 循环 |
| `V` | 显示 / 隐藏字幕 |
| `S` | 截图 |
| `I` | 展开 / 收起调节面板 |
| `L` | 播放列表 |
| `G` | 影视厅 |
| `H` | 显隐控制栏（全屏手动模式） |
| `Tab` | 实时参数 HUD |
| `Ctrl+O` / `Ctrl+U` | 打开文件 / 打开网络流 |

## 内置着色器（`runtime/shaders/`）

- `kinolux_adaptive_sharpen.glsl` — 自适应锐化
- `kinolux_anime4k.glsl` — Anime4K 线条增强
- `kinolux_anime_edge.glsl` — 动漫轮廓增强
- `kinolux_cas.glsl` — FidelityFX CAS 锐化
- `kinolux_cinema_tone.glsl` — 胶片色调
- `kinolux_clarity.glsl` — 细节清晰度
- `kinolux_night_clarity.glsl` — 夜间暗部提亮
- `kinolux_vibrance.glsl` — 自然饱和度

## 许可证

- 源码采用 [MIT License](LICENSE)。
- 自行获取的 `libmpv-2.dll` 与 `ffmpeg.exe` 遵循其各自的上游许可证（通常为 LGPL/GPL）。
