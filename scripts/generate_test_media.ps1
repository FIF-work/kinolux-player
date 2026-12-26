param(
    [string]$OutDir = "",
    [string]$Ffmpeg = ""
)
$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $root "test_media"
}
if ([string]::IsNullOrWhiteSpace($Ffmpeg)) {
    $Ffmpeg = Join-Path $root "runtime\ffmpeg.exe"
}
if (-not (Test-Path -LiteralPath $Ffmpeg)) {
    Write-Error "未找到 ffmpeg 可执行文件：$Ffmpeg"
    exit 1
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

# PowerShell 7+ requires registering CodePagesEncodingProvider before requesting GB18030.
try {
    [System.Text.Encoding]::RegisterProvider([System.Text.CodePagesEncodingProvider]::Instance)
} catch {
    # Ignore on Windows PowerShell 5.1 where legacy encodings are built in.
}

$assPath = Join-Path $OutDir "test_styled.ass"
$srtEnPath = Join-Path $OutDir "test_sample.en.srt"
$srtGbPath = Join-Path $OutDir "test_gb18030.srt"
$chaptersPath = Join-Path $OutDir "chapters.txt"
$mkvPath = Join-Path $OutDir "kinolux_demo_multitrack.mkv"
$mp4Path = Join-Path $OutDir "kinolux_demo_movtext.mp4"
$webmPath = Join-Path $OutDir "kinolux_demo_vtt.webm"

try {
    # 1. External UTF-8 ASS subtitle with styling & positioning
    $assUtf8 = @"
[Script Info]
Title: Kinolux Test ASS
ScriptType: v4.00+
PlayResX: 1280
PlayResY: 720
ScaledBorderAndShadow: yes

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Microsoft YaHei UI,42,&H00F4F8F8,&H0000FFFF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2.5,1.2,2,40,40,36,1
Style: TopNote,Microsoft YaHei UI,28,&H00FFBA66,&H000000FF,&H00000000,&H80000000,1,0,0,0,100,100,0,0,1,2,0,8,40,40,26,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:00.50,0:00:04.50,Default,,0,0,0,,{\fad(300,300)}你好，Kinolux Player！ASS 特效中文字幕测试
Dialogue: 1,0:00:00.80,0:00:04.50,TopNote,,0,0,0,,{\pos(640,56)}顶部定位字幕测试 · libass 渲染
Dialogue: 0,0:00:04.80,0:00:09.50,Default,,0,0,0,,{\c&H0066CCFF&}色彩标签 & 淡入淡出效果{\r} — 帧率 24fps 源视频
Dialogue: 0,0:00:09.80,0:00:14.50,Default,,0,0,0,,全部章节、双音轨、内嵌多字幕验证完成
"@
    [System.IO.File]::WriteAllText($assPath, $assUtf8, [System.Text.UTF8Encoding]::new($false))

    # 2. External English SRT (for dual-subtitle testing)
    $srtEn = @"
1
00:00:00,500 --> 00:00:04,500
Hello Kinolux Player! Dual-subtitle English track.

2
00:00:04,800 --> 00:00:09,500
Testing smooth seeking, chapters, and EQ filters.

3
00:00:09,800 --> 00:00:14,500
All embedded & external subtitle paths verified.
"@
    [System.IO.File]::WriteAllText($srtEnPath, $srtEn, [System.Text.UTF8Encoding]::new($false))

    # 3. External GB18030 Chinese SRT (to test automatic encoding detection)
    $srtZh = @"
1
00:00:00,500 --> 00:00:05,000
GB18030 编码外挂字幕自动转码测试成功！

2
00:00:05,500 --> 00:00:12,000
拖入播放器即可无乱码渲染。
"@
    $gbEnc = [System.Text.Encoding]::GetEncoding("GB18030")
    [System.IO.File]::WriteAllBytes($srtGbPath, $gbEnc.GetBytes($srtZh))

    # 4. FFmetadata chapters
    $chapters = @"
;FFMETADATA1
title=Kinolux Player Multi-Track Demo
[CHAPTER]
TIMEBASE=1/1000
START=0
END=5000
title=开场 · 色彩与 ASS 测试
[CHAPTER]
TIMEBASE=1/1000
START=5000
END=10000
title=第二章 · 音频均衡与双字幕
[CHAPTER]
TIMEBASE=1/1000
START=10000
END=15000
title=尾声 · 帧率与插帧验证
"@
    [System.IO.File]::WriteAllText($chaptersPath, $chapters, [System.Text.UTF8Encoding]::new($false))

    # 5. Generate 15s 1280x720 24fps H.264 MKV with 2 audio tracks, 2 embedded subtitles, 3 chapters
    Write-Host "Generating multi-track MKV..."
    & $Ffmpeg -y -hide_banner -loglevel error `
        -f lavfi -i "testsrc2=size=1280x720:rate=24:duration=15" `
        -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=15" `
        -f lavfi -i "sine=frequency=523:sample_rate=48000:duration=15" `
        -i $assPath `
        -i $srtEnPath `
        -i $chaptersPath `
        -map 0:v -map 1:a -map 2:a -map 3:s -map 4:s -map_metadata 5 -map_chapters 5 `
        -c:v libx264 -preset fast -crf 22 -pix_fmt yuv420p `
        -c:a aac -b:a 128k `
        -c:s:0 ass -c:s:1 srt `
        -metadata:s:a:0 language=zho -metadata:s:a:0 title="中文主音轨" `
        -metadata:s:a:1 language=eng -metadata:s:a:1 title="English Alt" `
        -metadata:s:s:0 language=zho -metadata:s:s:0 title="简体特效 (ASS)" `
        -metadata:s:s:1 language=eng -metadata:s:s:1 title="English (SRT)" `
        -disposition:s:0 default `
        -filter:a "volume=0.06" `
        $mkvPath
    if ($LASTEXITCODE -ne 0) {
        throw "ffmpeg 生成 MKV 失败（退出码 $LASTEXITCODE）"
    }

    # 6. Generate MP4 with embedded MOV_TEXT subtitle
    Write-Host "Generating MP4 with mov_text subtitle..."
    & $Ffmpeg -y -hide_banner -loglevel error `
        -f lavfi -i "smptehdbars=size=1280x720:rate=24:duration=8" `
        -f lavfi -i "sine=frequency=330:sample_rate=48000:duration=8" `
        -i $srtEnPath `
        -map 0:v -map 1:a -map 2:s `
        -c:v libx264 -preset fast -crf 23 -pix_fmt yuv420p `
        -c:a aac -b:a 96k -c:s mov_text `
        -metadata:s:s:0 language=eng -metadata:s:s:0 title="MOV Text Embedded" `
        -filter:a "volume=0.05" `
        $mp4Path
    if ($LASTEXITCODE -ne 0) {
        throw "ffmpeg 生成 MP4 失败（退出码 $LASTEXITCODE）"
    }

    # 7. Generate WebM with VP9/Opus + WebVTT subtitle
    Write-Host "Generating WebM with WebVTT subtitle..."
    & $Ffmpeg -y -hide_banner -loglevel error `
        -f lavfi -i "testsrc=size=960x540:rate=24:duration=6" `
        -f lavfi -i "sine=frequency=392:sample_rate=48000:duration=6" `
        -i $srtEnPath `
        -map 0:v -map 1:a -map 2:s `
        -c:v libvpx-vp9 -b:v 600k -deadline realtime -cpu-used 6 `
        -c:a libopus -b:a 64k -c:s webvtt `
        -filter:a "volume=0.05" `
        $webmPath
    if ($LASTEXITCODE -ne 0) {
        throw "ffmpeg 生成 WebM 失败（退出码 $LASTEXITCODE）"
    }
} finally {
    if (Test-Path -LiteralPath $chaptersPath) {
        Remove-Item -LiteralPath $chaptersPath -Force -ErrorAction SilentlyContinue
    }
}

Get-ChildItem -LiteralPath $OutDir | Select-Object Name, @{N = 'KB'; E = { [math]::Round($_.Length / 1KB, 1) } }
