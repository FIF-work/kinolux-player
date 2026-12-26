# Kinolux Player Design System Master File

> 本规范与 `src/ui/theme.rs`、`src/ui/icons.rs` 实际代码保持一致，面向桌面极简影院级播放器界面（Rust + `eframe`/`egui` 0.31）。

---

## 1. 设计原则

- **极简无框影院质感**：深色默认以低反射石墨黑底衬托画面，浅色提供柔和工作室日光主题；避免刺眼纯白描边与厚重卡片边框。
- **双主题 AA 无障碍对比度**：所有正文、次级文字、弱化提示、语义状态色与危险按钮白字均通过 **WCAG AA ≥ 4.5:1** 实测校验（含 `surface` 表面）。
- **零 Emoji 图标**：全站图标均通过 `src/ui/icons.rs` 几何矢量绘制，统一圆角端点/连接与物理像素对齐（`theme::snap_px`）。
- **一致性交互状态**：所有可点击控件均具备指针手型、平滑 Hover 过渡（`animate_bool_responsive`）、按压态、禁用态与键盘焦点环（`has_focus()`）。

---

## 2. 色彩体系（`Palette` Token）

> 所有带透明度颜色在深/浅双主题中统一使用 `Color32::from_rgba_unmultiplied` 构造，避免 premultiplied 混用引起的插值偏差。

### 深色主题（Dark）

| Token | Hex / RGBA | 用途 | 对比度（实测） |
|---|---|---|---|
| `CANVAS_BLACK` | `#000000` | 视频画布纯黑衬底 | — |
| `studio_bg` | `#0B0C0F` | 主界面背景 | — |
| `drawer_bg` | `#0D0E12` | 右侧抽屉面板背景 | — |
| `drawer_overlay_bg` | `rgba(13, 14, 18, 226)` | 悬浮抽屉半透明底 | — |
| `dock_bg` | `rgba(12, 14, 18, 178)` | 底部控制栏浮层 | — |
| `topbar_bg` | `rgba(12, 14, 18, 168)` | 顶部标题栏浮层 | — |
| `card_bg` | `#14171D` | 分组卡片底色 | — |
| `card_border` | `transparent` | 深色模式无边框卡片 | — |
| `surface` | `#1C2028` | 按钮/轨道/标签底色 | — |
| `surface_hover` | `#262A34` | 悬停底色 | — |
| `surface_active` | `#303540` | 按压/激活底色 | — |
| `hairline` | `#20242D` | 1px 弱分隔线 | — |
| `hairline_strong` | `#303642` | 强分隔线 / 中点刻度 | — |
| `text_primary` | `#DEE2EA` | 主文字 | 12.57–15.06:1 |
| `text_secondary` | `#9CA3B0` | 次级文字 / 数值 | 6.43–7.71:1 |
| `text_muted` | `#8A93A6` | 分组标题 / 弱提示 | 5.29–6.34:1 |
| `accent` | `#DCE2EC` | 强调色（主按钮/激活态） | — |
| `accent_fg` | `#0E0F13` | 强调色上前景 | 14.71:1 (vs `accent`) |
| `accent_soft` | `#222732` | 柔和激活底色 / 光晕 | — |
| `play_hover` | `#F8FAFC` | 圆形播放按钮悬停 | — |
| `slider_fill` | `#DCE2EC` | 滑块已填轨道 | — |
| `slider_knob` | `#EEF2F8` | 滑块圆柄 | — |
| `seek_rail` | `#303542` | 滑块/进度条底轨 | — |
| `thumb_active_bg` | `#383D4A` | 分段控件滑动块 | — |
| `status_ok` | `#52C47E` | 成功/就绪状态 | 7.43–8.90:1 |
| `status_amber` | `#DCAC52` | 警告/提示状态 | 7.82–9.37:1 |
| `status_danger` | `#E86C72` | 错误/异常文字 | 5.30–6.35:1 |
| `danger_bg` | `#B83B44` | 危险按钮底色 | — |
| `danger_fg` | `#FFFFFF` | 危险按钮文字 | 5.60:1 (vs `danger_bg`) |
| `focus_ring` | `rgba(220, 226, 236, 170)` | 键盘焦点描边 | — |
| `modal_bg` | `#121419` | 弹窗底色 | — |
| `hud_bg` | `rgba(12, 13, 17, 234)` | 参数 HUD 浮层 | — |
| `hud_opaque_bg` | `#0E1015` | 参数 HUD 实底 | — |

### 浅色主题（Light）

| Token | Hex / RGBA | 用途 | 对比度（实测） |
|---|---|---|---|
| `studio_bg` | `#F2F4F8` | 主界面背景 | — |
| `drawer_bg` | `#F6F7FA` | 右侧抽屉面板背景 | — |
| `drawer_overlay_bg` | `rgba(246, 247, 250, 236)` | 悬浮抽屉半透明底 | — |
| `dock_bg` | `rgba(248, 249, 252, 238)` | 底部控制栏浮层 | — |
| `topbar_bg` | `rgba(242, 244, 248, 228)` | 顶部标题栏浮层 | — |
| `card_bg` | `#FFFFFF` | 分组卡片底色 | — |
| `card_border` | `rgba(20, 30, 48, 12)` | 浅色卡片微弱描边 | — |
| `surface` | `#EBEEF3` | 按钮/轨道/标签底色 | — |
| `surface_hover` | `#E1E6EE` | 悬停底色 | — |
| `surface_active` | `#D6DCE6` | 按压/激活底色 | — |
| `hairline` | `rgba(20, 30, 48, 18)` | 1px 弱分隔线 | — |
| `hairline_strong` | `rgba(20, 30, 48, 36)` | 强分隔线 / 中点刻度 | — |
| `text_primary` | `#2A303C` | 主文字 | 11.38–13.24:1 |
| `text_secondary` | `#4E5666` | 次级文字 / 数值 | 6.34–7.38:1 |
| `text_muted` | `#5E6778` | 分组标题 / 弱提示 | 4.90–5.70:1 |
| `accent` | `#425672` | 强调色 | — |
| `accent_fg` | `#FCFDFF` | 强调色上前景 | 7.35:1 (vs `accent`) |
| `accent_soft` | `rgba(66, 86, 114, 28)` | 柔和激活底色 / 光晕 | — |
| `play_hover` | `#32435A` | 圆形播放按钮悬停 | — |
| `slider_fill` | `#4E6280` | 滑块已填轨道 | — |
| `slider_knob` | `#FFFFFF` | 滑块圆柄 | — |
| `seek_rail` | `rgba(30, 42, 62, 30)` | 滑块/进度条底轨 | — |
| `thumb_active_bg` | `#FFFFFF` | 分段控件滑动块 | — |
| `shadow_soft` | `rgba(20, 30, 48, 26)` | 浅色微投影 | — |
| `status_ok` | `#1A7644` | 成功/就绪状态 | 4.86–5.65:1 |
| `status_amber` | `#925C0E` | 警告/提示状态 | 4.80–5.59:1 |
| `status_danger` | `#B02C36` | 错误/异常文字 | 5.54–6.44:1 |
| `danger_bg` | `#B83B44` | 危险按钮底色 | — |
| `danger_fg` | `#FFFFFF` | 危险按钮文字 | 5.60:1 (vs `danger_bg`) |
| `focus_ring` | `rgba(66, 86, 114, 175)` | 键盘焦点描边 | — |
| `modal_bg` | `#FCFDFF` | 弹窗底色 | — |
| `hud_bg` | `rgba(248, 249, 252, 242)` | 参数 HUD 浮层 | — |
| `hud_opaque_bg` | `#F8F9FC` | 参数 HUD 实底 | — |

> 全局兼容常量（`STATUS_OK`、`AMBER`、`DANGER`、`CANVAS_BLACK`）与 `Palette` 保持同步；新增界面代码优先读取 `pal().status_ok` / `status_amber` / `status_danger` / `danger_bg` / `danger_fg` 以随明暗模式自动切换。

---

## 3. 字体排版

- **主字体族**：Windows 优先加载 `Microsoft YaHei UI`（`msyh.ttc`），同时统一承担中英文渲染以维持一致的字重与基线；失败时按 `msyhl.ttc` → `simhei.ttf` → `segoeui.ttf` 依次回退（主 CJK 字体加载成功时不读 `segoeui.ttf`，节省内存与启动 IO）。
- **粗体字体族**：`FONT_FAMILY_BOLD = "bold"`（`theme::bold_font(size)`），Windows 优先加载 `msyhbd.ttc`，确保标题具备真实字重层级。
- **macOS / Linux**：分别回退至 `PingFang.ttc` / `STHeiti Light.ttc` 与 `NotoSansCJK` / `wqy-zenhei.ttc`。

| TextStyle | 字号 | 字体族 |
|---|---|---|
| `Heading` | `18.0` | `Proportional` |
| `Body` | `12.0` | `Proportional` |
| `Button` | `11.5` | `Proportional` |
| `Small` | `11.0` | `Proportional` |
| `Monospace` | `11.0` | `Monospace`（尾部附加 CJK 回退） |

---

## 4. 布局、圆角、间距与动效 Token

| 分类 | Token / 数值 | 说明 |
|---|---|---|
| 圆角 | `RADIUS_SM = 6.0` | 按钮、标签、滑块焦点框 |
| 圆角 | `RADIUS_MD = 10.0` | 卡片、菜单、浮层 |
| 圆角 | `RADIUS_LG = 14.0` | 窗口、弹窗 |
| 抽屉宽度 | `DRAWER_WIDTH = 324.0` | 右侧调节面板基准宽度（窄屏自适应最小 `260px`） |
| 控件间距 | `item_spacing = (8, 6)` | 标准控件水平/垂直间距 |
| 按钮内距 | `button_padding = (10, 5)` | 胶囊按钮默认内距 |
| 卡片内距 | `Margin::symmetric(12, 10)` | 分组卡片内边距 |
| 滑块轨道 | `height = 3.6` / 竖向 `3.4` | 无边框软轨滑块 |
| 滑块响应阈值 | `< 236.0px` | 自动切换为「标签+数值」与「全宽滑块」双行堆叠 |
| 滑动控件动效 | `0.14s` | `segmented_control` 滑块平移动画 |
| 状态过渡 | `animate_bool_responsive` | 按钮悬停、开关切换、滑块圆柄缩放 |
| 滚动条 | `bar_width = 4.0`, `floating = true` | 悬浮细滚动条 |

---

## 5. 图标规范（`src/ui/icons.rs`）

- 统一描边宽度：`(s * 0.105).clamp(1.2, 1.9)`，通过 `round_line` / `round_polyline` / `round_closed_polyline` 实现真圆角端点与连接。
- 物理像素对齐：关键水平/垂直线段经 `theme::snap_px(ctx, v)` 对齐物理像素网格，消除高分屏半像素发虚。
- 明确区分语义形状：`Settings`（齿轮）vs `Sliders`（均衡滑杆）；`FileOpen`（打开文件夹）vs `Folder`（闭合文件夹）；`Repeat`（双箭头循环）；`Shuffle`（交叉双箭头）；`LoopAB`（几何区间括弧）；`Pin`（图钉轮廓）。
- 图标按钮包含悬停渐变、按压缩小收缩、禁用弱化及键盘焦点环。
- 禁止使用 Emoji 替代界面图标。

---

## 6. 交互与交付检查清单

- [ ] 文本与背景对比度 ≥ 4.5:1（深/浅双主题 `text_primary`、`text_secondary`、`text_muted`、`status_*`、`danger_fg/bg`）
- [ ] 可点击控件具备 `PointingHand` 光标、Hover/Active/Disabled 与键盘焦点环
- [ ] 滑块支持拖拽、右侧 `DragValue` 精确输入/微调，以及双击标签或滑块重置默认值
- [ ] 抽屉窄至 `260px` 时滑块自动双行堆叠，无挤压与溢出
- [ ] 无硬编码 Emoji 图标，线条经 `snap_px` 对齐
