# Wave 5 阶段一 · Excel「开始」与 Word「审阅」

2026-11-30 在 Windows 11 专业版 26300、Core i7‑1165G7、Intel Iris Xe、1920 × 1080、60 Hz 上以工作区 Release 程序验收。两个后端均实报 `scale_factor = 1.0`（96 DPI）。工作区 HEAD 为 `6e293e8`。本报告覆盖 Track 5B 的两个标杆页。

**验收结论**　Excel「开始」与 Word「审阅」已在两种后端打通，四项离线工程门禁通过。在本机 60 Hz 屏幕上，GPU 滚动 P50 为 16.61 ms，软件后端滚动 P95 从 686.93 ms 降至 39.66 ms。当前继续采用纯 Rust iced 0.14。软件后端的尾帧仍超过一个刷新周期，125% 系统缩放的真实微软拼音候选窗按用户选择保留独立复核。全面美化阶段留待产品验收确认。

## Excel 与 Word 的交付范围

| 功能 | 交互及持久化结果 |
| --- | --- |
| Excel「开始」 | 剪贴板、字体、对齐、数字、编辑与视图五个左对齐分组。格式刷支持单次、连续和 Esc，粘贴、剪切、复制调用原编辑命令。已接字体字号、B/I/U/删除线、垂直及水平对齐、缩进、自动换行、合并居中、五种边框、千分位和小数位；网格按真实样式绘制。聚光灯仅改变当前工作簿视图。 |
| 文档色彩 | 按 OPC 关系读取实际主题部件。色板展示 10 个主题槽的 6 行亮度和 10 个标准色。主题写为 `theme` 和 `tint`，标准色及自定义 Hex 写为 `FFRRGGBB`。无填充与自动字色独立编码。追加样式时按原字体、填充和边框的独立下标映射，保留旧资源。切换界面主题后文档修订号与已选颜色保持一致。 |
| Word「审阅」 | 批注、修订、变更、文字和查找使用共享组件。选批注定位到正文锚点，选中正文时同步标示相交批注。修订命令完成后恢复有方向的原文选区；遇到删除文字，锚点按保留下来的正文重定位。字体色和文字底纹沿用同一色板；任意 RGB 文字底色使用 Word 原生 run 底纹。查找条按需打开。 |
| 浮层的输入与绘制 | 浮层跨功能区、公式栏和网格。方向键移动 7 × 10 色块焦点，Enter 应用，Hex 输入框 Enter 单次提交并交回网格。点击外部一次关闭，下一次点击才能选格。实际 iced 控件树在 tiny-skia 和 wgpu 上命中同一单元格。 |
| 窄窗 | 以逻辑像素计算，宽度 960 时直接显示「接受并转到下一条」，959 时收到「更多」。Alt 打开，Enter 或 A 触发一次。宽窗和窄窗共用命令及选区恢复实现。 |

## 窄窗变更速度实验

计时从有直接按钮的宽窗版本开始，至窄窗实现与验收测试首次格式化落盘。差异按本地保存的实验前版本单独统计。

| 文件 | 增加 | 删除 | 实验内容 |
| --- | ---: | ---: | --- |
| `crates/wenlan-app/src/shell/view/editors/ribbon/gate.rs` | 47 | 0 | 断点、直接按钮、菜单和访问键 |
| `crates/wenlan-app/src/shell/input.rs` | 14 | 0 | 窗宽变化与 Alt / Enter 分派 |
| `crates/wenlan-app/src/shell/tests/office.rs` | 60 | 0 | 跨阈值、接受一条、保留反向选区 |
| 合计 | **121** | **0** | 含 60 行回归测试 |

开始为 15:05:12.817，结束为 16:14:38.121（UTC+8），墙钟跨度 **69 分 25.304 秒**，包含其间等待及穿插工作。首次独立用例执行 0.77 秒。回归同时断言一次键盘操作仅接受一条修订，返回同一四字原文选区并保留反向活动端。实验前快照与时间戳位于 `target/acceptance/step10-wave5/experiment/`。

## 新增回归用例

| 位置 / 测试 | 可复查的断言 |
| --- | --- |
| `xlsx/styles.rs · seventy_document_colors_survive_real_relationship_and_independently_interned_tables` | 实际非默认主题路径；全部 70 项分别用于字体和填充；包含同 RGB 不同主题身份、自动、无填充；重开后检查语义、预览色及未改原部件。 |
| `workbook/formatting.rs · edges_wrap_indent_vertical_font_and_grouped_decimal_survive_save_and_undo` | 对齐、边框、换行、缩进、字体与数字格式能保存、重开、撤销。 |
| `workbook/formatting.rs · painter_copies_only_style_once_or_continuously_and_undo_restores_target` | 单次/连续格式刷、退出、目标值保留与撤销。 |
| `shell/tests/gate.rs · palette_arrows_apply_correct_theme_hex_stays_explicit_and_dismiss_preserves_active_cell` | 方向键、Enter、显式 Hex、文件回读、切换界面主题后色值及修订保持。 |
| `shell/tests/gate.rs · real_palette_overlay_consumes_outside_press_and_release_on_both_renderers` | 同一真实窗口树分别实例化两个渲染器；外部按下与释放均不产生网格命令，第二次点击在两端命中同一格。 |
| `shell/tests/gate.rs · hex_text_widget_submits_once_and_returns_keyboard_to_grid` | 向真实输入控件发送鼠标和逐字键盘事件，Enter 后修订号只加一，再按左右键可以在原格与相邻格间往返。 |
| `shell/tests/gate.rs · composition_escape_keeps_palette_open_until_second_escape_at_125_percent` | 注入 1.25 缩放和预编辑，首次 Esc 仅取消预编辑；第二次关闭浮层。 |
| `shell/tests/gate.rs · word_comment_anchor_selects_exact_chinese_range_and_colors_keep_that_range` | 精确选中含代理对的「乙😀丙」，缩窄输入区域时实测字形和 TSF 矩形同步缩小。审阅命令与两次着色后仍保留原选区，保存后相邻文字无污染。 |
| `shell/tests/office.rs · review_overflow_alt_applies_one_revision_and_returns_directed_selection` | 宽窄双阈值、访问键、一次操作一次修订、选区方向。 |


## Release 双后端实测

同一台机器顺序启动 GPU 与 `--software`。采集器在两个进程的临时目录独立读取到字节相同的原件。`季度预算.xlsx` 的 SHA‑256 为 `b81cfa10f5c9434d59cd1ce7c74e3fe51ba6a44deabb0ca48c91f3f1832fb2d6`，`季度交付报告.docx` 为 `7fe899ecff5e60776589bb63d88db33a4722fa7b7218016678ac4a73ba20ab34`。

| 指标 | wgpu | tiny-skia |
| --- | ---: | ---: |
| 连续滚动帧间隔 P50 / P95（ms） | 16.61 / **18.98** | 24.45 / **39.66** |
| 滚动分派至绘制回调 P95（ms） | 3.60 | 2.99 |
| 方向键到首次确认像素变化的上界 P50 / P95（ms） | 49.29 / 51.06 | 78.79 / 85.94 |
| 进程树 CPU 时间（ms/帧） | 3.18 | **25.69** |
| 滚动时进程树私有工作集，中位数（MB / MiB） | 323.90 / 308.89 | 51.68 / 49.29 |
| 本次打开两份文件和截图期间的进程树峰值私有工作集（MiB） | 331.29 | 62.58 |

- 每个后端执行 64 次真实网格滚动命令，舍弃最初 4 次。P95 使用最近秩，统计连续绘制回调间隔，包含事件调度与上一帧的合成、呈现等待。显示器每个刷新周期 16.67 ms。
- 输入测试在实际 Shell 键盘事件入口交替发出 12 次上下方向键，并从真实窗口反复采样，直至网格区域发生变化。每次确认 GPU 端有 44,305 个像素改变，软件端有 44,243 个。数值包含读回和检测开销，物理键盘至屏幕发光的延迟仍需专用硬件测量。
- CPU 取第 5 至第 64 帧期间整棵进程树的 Win32 用户态和内核态累计时间差，除以 59 个帧间隔。私有工作集来自 `PROCESS_MEMORY_COUNTERS_EX2.PrivateWorkingSetSize`，先汇总同时存活进程再取中位数。GPU 样本含 1 个进程，软件样本含 2 个。两组正式性能采样顺序执行，采样前已结束该轮编译及全工作区测试，主桌面继续正常办公。
- 首轮同题样本中软件滚动 P95 为 686.93 ms，CPU 为 613.61 ms/帧。改用有界文字段落、复用最近两帧字形布局，并把可见网格作为一个重绘区域后，分别下降 **94.2%** 和 **95.8%**。GPU 保留原几何路径。原始样本与正式样本一并存放。[首轮软件数据](../../target/acceptance/step10-wave5/probe/before-grid/software-measurement.json) · [正式数据](../../target/acceptance/step10-wave5/perf.json)
- 两个后端的色板边框均跨过公式栏并覆盖后方网格，包含完整的 Hex 输入和「应用」。按相同物理坐标核对色块中心，**70/70 的 RGB 相等**。样本为 69 个不同 RGB，有两个不同语义色块显示相同颜色。两端外框左右边界都在 x=198、441。5A 的 GPU 阴影和软件抗锯齿导致外缘像素有所差异。窄窗为 860 × 740，宽窗为 1200 × 740。聚光灯图中 A3 的两行文字位于同一单元格内，宽窄 Word 图均可见正文选区及其批注。[像素和尺寸核对](../../target/acceptance/step10-wave5/visual-check.json)


## 离线工程门禁

| 实跑命令 | 最终结果 |
| --- | --- |
| `rustfmt --edition 2024 --config skip_children=true --check <修改及新增 .rs>` | 覆盖共享工作区 77 个文件，退出码 0，格式差异 0。[记录](../../target/acceptance/step10-wave5/format-count.txt) |
| `cargo check --workspace --all-targets --locked --offline` | `Finished dev profile [unoptimized + debuginfo] target(s) in 3.32s`，退出码 0，编译器警告 0。[日志](../../target/acceptance/step10-wave5/verified-check.log) |
| `cargo test --workspace --locked --offline` | 85 组测试结果，**589 通过 / 0 失败 / 15 忽略**，退出码 0。Cargo 的 7.11 s 为测试二进制构建时间，各组实际执行时间见日志。忽略项含真实微软拼音、外部 Office 校样、LibreOffice 互验与云盘占位文件。[计数](../../target/acceptance/step10-wave5/verified-count.txt) · [全日志](../../target/acceptance/step10-wave5/tests.log) |
| `cargo build --release --locked --offline -p wenlan-app` | `Finished release profile [optimized] target(s) in 1m 51s`，退出码 0，编译器警告 0。[日志](../../target/acceptance/step10-wave5/verified-release.log) |

[Release 可执行文件](../../target/release/wenlan-app.exe) 为 65,035,776 字节，SHA‑256 为 `DC08EEB57AEFFE84BB9992D46BF87316EB412363F7B56B8C1659A65C89818F25`。两个后端共 10 张压缩 PNG，合计 1,373,030 字节。本次收尾统计整个 `target/` 为 33,737,668,040 字节（31.42 GiB），BMP 数量 0。新代码沿用现有依赖，23 个本轮 Rust 文件通过 `git diff --check` 与 unsafe / 占位宏核查。成果保留在本地工作区，暂存区为空。[磁盘统计](../../target/acceptance/step10-wave5/disk.json)


## 实窗与复跑

验收根目录为 `target/acceptance/step10-wave5/`。每个后端有四张标杆页实窗图和一张滚动测量结束图。每张 PNG 旁边的 JSON 记录窗口尺寸、DPI 和进程 ID。

| 实窗 | GPU | 软件 |
| --- | --- | --- |
| Excel「开始」与色板 | [GPU 色板](../../target/acceptance/step10-wave5/gpu/excel-palette.png) | [软件色板](../../target/acceptance/step10-wave5/software/excel-palette.png) |
| Excel 聚光灯、换行及边框 | [GPU 工作表](../../target/acceptance/step10-wave5/gpu/excel-spotlight.png) | [软件工作表](../../target/acceptance/step10-wave5/software/excel-spotlight.png) |
| Word 宽窗、批注选区 | [GPU 宽窗](../../target/acceptance/step10-wave5/gpu/word-wide.png) | [软件宽窗](../../target/acceptance/step10-wave5/software/word-wide.png) |
| Word 窄窗、接受下一条浮层 | [GPU 窄窗](../../target/acceptance/step10-wave5/gpu/word-narrow.png) | [软件窄窗](../../target/acceptance/step10-wave5/software/word-narrow.png) |
| Excel 滚动与按键反馈终帧 | [GPU 终帧](../../target/acceptance/step10-wave5/gpu/excel-scroll.png) | [软件终帧](../../target/acceptance/step10-wave5/software/excel-scroll.png) |

同机复跑可在独立输入桌面调用以下命令。普通直接启动时会弹出可见窗口。命令从仓库根目录运行。

```powershell
.\target\release\wenlan-app.exe --capture-wave5 target\acceptance\step10-wave5\gpu --capture-hold-ms 0
.\target\release\wenlan-app.exe --software --capture-wave5 target\acceptance\step10-wave5\software --capture-hold-ms 0
```

本轮用 `probe/isolate.py` 在独立 Win32 desktop 创建窗口，在主桌面继续办公期间完成采集。GPU 与软件使用相同的 Ribbon、交互处理以及同一组工作簿和文稿。程序从已渲染的窗口表面读取 PNG。测量滚动时仅计时，测量按键反馈时读像素。Windows 输入队列保持属于办公桌面。

## 文件清单

| 归属 | 仓库内相对路径 |
| --- | --- |
| 表格样式及 OOXML | `crates/wenlan-calc/src/style.rs`。`crates/wenlan-ooxml/src/xlsx/{colors,styles,save}.rs` |
| 应用文稿和工作簿 | `crates/wenlan-app/src/office.rs`。`crates/wenlan-app/src/office/{workbook,sheets,word_edit,word_review}.rs`。`crates/wenlan-app/src/office/workbook/{formatting,grid}.rs`、`workbook/grid/labels.rs` |
| Ribbon 与输入 | `crates/wenlan-app/src/shell/{actions,input}.rs`、`shell/view/editors.rs`、`shell/view/editors/ribbon.rs`、`shell/view/editors/ribbon/gate.rs`、`shell/view/editors/ribbon/gate/picker_surface.rs` |
| 采样和回归 | `crates/wenlan-app/src/shell/{capture,capture_gate,tests}.rs`、`shell/tests/{gate,office}.rs` |
| 验收文档 | `docs/architecture/STEP-10-WAVE5-GATE1.md` |

5A 的 `popover`、`color_picker`、`ribbon_kit` 和图标直接复用。Cargo 清单、锁文件及 `wenlan-model` 经 Git 检查无改动。

## 125% 微软拼音真机复核

用户选择继续在主桌面办公，将真实微软拼音候选窗保留给独占输入桌面。已在 1.25 逻辑缩放下注入组合态并验证双 Esc。Word 的 UTF‑16 选区及字形矩形随可用页宽同步缩放。隔离桌面的实窗截图均为 100%。

人工复核时，可在 125% 系统缩放打开 Excel 字号或颜色浮层，在单元格或 Word 正文用微软拼音输入 `ni'hao`。预编辑期间观察候选窗位置，第一次 Esc 应取消拼音并保持浮层，第二次关闭浮层。重新选词确认后应只产生一次提交。焦点返回后再用方向键检查原选区。

## 适用边界

本轮批注双向定位覆盖普通正文段落和跨段锚点。只有表格单元格、页眉或页脚锚点的外来批注仍可在列表阅读，可定位时才启用正文跳转。60 Hz 实测说明这两张标杆页可以沿用现有原生栈实现，持续 60 FPS、其他硬件和高刷显示器仍需各自采样。当前缺少支持更换全局 UI 框架的实测依据。

验收报告初次落盘时写到了仓库同级目录。报告已移回指定路径，当时新建的两个空目录已逐一核对并清除。

---

## Track 5C · 独立交叉复核、PPT WPS 联调与最终收口（2026-12-01）

在 Track 5B 落地后，Antigravity 完成独立交叉验收、演示端 WPS 能力联调与最终离线门禁复跑：

1. **双后端实窗图目视与脚本复核**：
   - 运行独立脚本 [gate1-verify.ps1](wave5/gate1-verify.ps1)，确认本机显示口径 `Intel(R) Iris(R) Xe Graphics · 1920 × 1080 @ 60 Hz`，`target/acceptance/step10-wave5/` 下共 10 张 PNG 全部尺寸合规、非白墨迹分布一致（47.68%–55.70%）、零 `.bmp` 文件。
   - 逐张目视审查 GPU（`wgpu`）与软件（`tiny-skia`）各 4 张标杆页截图（`excel-palette.png`、`excel-spotlight.png`、`word-wide.png`、`word-narrow.png`）：70 色浮层与窄窗「接受并转到下一条 (A)」溢出菜单在双后端均跨公式栏/标尺/网格顶层绘制，无裁切与反盖，聚光灯行列引导带、换行与边框清晰一致。
2. **PowerPoint WPS 工作区联调补齐**：
   - OOXML 底层（`crates/wenlan-ooxml/src/pptx/{theme.rs,pptx.rs}`）新增 20 种原生矢量形状预设 `WPS_SHAPE_PRESETS`、语义主题画刷 `SlidePaint`（`<a:schemeClr>` + `<a:lumMod>`/`<a:lumOff>`）、母版 10 槽色板提取 `theme_palette_slots` 及原位填充/轮廓/预设/背景修改。
   - 桌面端（`crates/wenlan-app/src/office/{slide_edit.rs,office.rs}`、`shell/view/editors/ribbon/{gate.rs,ribbon.rs}`、`shell/input.rs`）将 20 种 WPS 形状库浮层、70 色形状填充/轮廓/语义背景浮层（随五套主题切换实时联动）及舞台三分线参考线开关接入 PPT「开始 / 插入 / 设计」Ribbon。
3. **最终四道离线门禁与便携分发包**：
   - `rustfmt --edition 2024 --config skip_children=true --check`：77 个修改/新增 `.rs` 文件 0 格式差异。
   - `cargo check --workspace --all-targets --locked --offline`：退出码 0，0 错误 / 0 警告。
   - `cargo test --workspace -j 2 --locked --offline`：85 组测试 **590 通过 / 0 失败 / 15 忽略**（含 `wave3_icons` 143/143 枚 SVG 渲染测试及新增 `pptx::theme::tests::shape_paint_presets_and_theme_slots_roundtrip_through_visual_pipeline`、`office::slide_edit::tests::wps_shape_presets_semantic_paints_and_guides_work_with_undo`、`shell::tests::gate::ppt_wps_shape_gallery_semantic_70_color_and_guides_work_through_shell`）。
   - `cargo build --release --locked --offline -p wenlan-app`：0 警告；最终 `wenlan-app.exe` 为 `65,087,488` 字节（SHA-256 `3676F47E8DD5DB7BD07BDB063571F73BBFD47E2C1DAD975BA3AAEBE4B32E3884`）。
   - Windows 便携版：`target/dist/wenlan-office-0.1.0-windows-x64-portable.zip` 为 `24,146,827` 字节（SHA-256 `E988F548B1B21C427380CF87B443C65EBC32984136D99332AA0A3A2476CD3E92`）。
4. **阶段一门禁最终结论**：
   - 保持纯 Rust `iced 0.14` + `wgpu` / `tiny-skia` 架构路线，不引入 WebView2 混合壳；全套 Wave 4 + Wave 5 阶段一成果已合入并具备推送 GitHub 条件。


