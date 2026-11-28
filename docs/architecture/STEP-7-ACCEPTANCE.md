# Step 7 本地验收 · 主壳、编辑器与桌面交互

本页记录 2026-11-27 的交互基线。实机故障修复与 Office 只读预览见 [Step 7 P0 实机复核](STEP-7-P0-ACCEPTANCE.md)。首页现有三种可编辑新建入口，最新 Release、离线门禁与真窗截图见 [Step 7 产品逻辑与桌面交互复核](STEP-7-PRODUCT-ACCEPTANCE.md)。

2026-11-27（北京时间），四道离线门禁通过。工作区测试 448 项通过、0 项失败、12 项按声明忽略。微软拼音专项另在最终 Release 上运行通过。GPU 与软件后端各拍摄并逐张检查 10 张真窗 PNG。

文澜 WenLan Office 的 Phase 1 桌面壳、Markdown、TXT 和 PDF 按 v3.1 验收。Step 6 已独立提交并推送至 `origin/main`，提交为 `6b19f25828f57cfb1d6346ce7d5976e0b69ed249`，父提交为设计定稿 `6b96562`。Step 7 留在本地工作区。[设计规范](../design/UI-DESIGN.md) · [Step 6 封口记录](STEP-6-ACCEPTANCE.md)

## 交付范围

| 页面 | 从正常入口可执行的操作 |
| --- | --- |
| 首页与文件 | 首页有六种文件新建卡、分类和路径筛选、置顶及最近打开。文件页有桌面、文档、下载、系统盘符和常用文件夹，支持目录树调宽、面包屑、列表与大图标、目录内新建、改名、移动和回收。Phase 1 的首页、频道栏和新建菜单已收起澜阁。知识库存储、迁移与 SVG 资产保留。 |
| 备份与设置 | 保存前的原件可按版本后台校验 SHA-256、只读预览、导出和恢复。回收站可放回原处或确认彻底删除。设置支持流畅动效、下次会话、默认 Markdown 主题和保存前历史版本。关闭历史后，最近一次可恢复的原件仍会保留。 |
| Markdown | 黛紫 `#593E8A` 文件按钮与五标签 Ribbon。开始页含段落样式卡，主题页含四种纸面和 780/960 px 版宽。代码语言显示 Rust、TypeScript 等标准名称。即时编辑隐藏围栏，源码模式可编辑标记。七类语法角色随纸面切换。支持代码折叠和复制反馈、源码、专注、打字机、字数、结构化 Word 导出与可搜索 PDF 导出。 |
| TXT | 松烟墨灰 `#49535E` 文件按钮与三标签 Ribbon。支持自动换行、显示原行尾、书签、跳行、大小写选项、正则查找替换、编码和行工具。查找可在状态栏查看进度和取消。无 BOM 且存在歧义的文件须预览后选择编码。 |
| PDF | 胭脂红 `#9E2A2B` 圆角文件按钮与阅读、批注、页面组织三区。纸页与缩略图均能打开上下文菜单，可高亮、添加中文便签、下划线或删除线，旋转、提取、插入空白页和移除页面。另存及提取在后台执行，取消后可重试，已存在的目标文件受保护。 |
| 全局搜索 | `Ctrl+K` 在最近文件和当前目录查文件名，Markdown、TXT、带文字层的 PDF 还可查正文。已打开的写作标签使用当前编辑内容。文本按 UTF-16 命中定位，PDF 按文件修订、页标识和字形坐标定位，页序调整后仍指向命中文字。 |

## 桌面交互与取证方式

| 项目 | 实现与验证 |
| --- | --- |
| 动效与可访问性 | 主频道竖条、频道栏、标签、侧栏、Ribbon、抽屉和浮层使用 180 ms 设计缓动。大纲和搜索跳转后，命中位置有微光提示。代码折叠、专注模式、打字机定位与 PDF 瓦片共用同一曲线。菜单、弹窗和 Toast 从 0.968 缩放到 1。用户关闭动效、Windows 关闭动画或使用软件绘制时直接呈现终态。正文定位保留可见选区。 |
| 窗口与会话 | 窗口失焦时顶栏淡化。真窗双击标题栏、单击最大化与还原按钮均在 1380 × 832 和 3440 × 1392 间往返。移动窗口后重启恢复到 (1041, 304)。最大化退出后冷启动恢复了最大化、两个文件的顺序和活动 Markdown。该人工式交互使用记录中的独立预览版，最终程序另作 PNG 和 TSF 验收。[实窗交互记录](../../target/acceptance/step7/desktop-interactive.md) |
| 滚动条、拖放与提示 | 悬浮滚动条加宽。外部文件入窗显示虚线提示，放下后按序开标签，遇到编码选择等待确认。分割线悬停 140 ms 高亮，可拖拽、双击复位。Smart Tooltip 标明操作和对应快捷键，首次等待 380 ms，相邻按钮在 120 ms 内接续可立即显示。时序、队列、锁定标签宽度和中断缓动通过状态测试验收。 |
| 右键、焦点与快捷键 | 文档标签、首页与文件列表、Markdown、TXT、PDF 纸页与缩略图按上下文提供菜单。Markdown/PDF 有悬浮快捷条，二级菜单支持鼠标和方向键。三键关闭支持 Y 保存并关闭、N 放弃、Esc 取消。外部冲突可另存、重开原件或继续编辑。菜单与弹窗约束键盘焦点，退出后归还编辑区。F1 与设置页均可打开依作用域生成的速查表。 |
| 可撤销操作与后台作业 | 移入回收站和批量行处理提供 5 秒撤销提示。任务可报告进度并取消，取消或失败保留原件。PDF 原样复制按字节报告进度，重写或提取按输出页数及最终发布阶段报告。测试验证取消后的无残留、目标已存在时的保护，以及重试后的文件可重新打开。 |

Word、Excel、PPT 的创建、格式图标与文件预览继续可用。v3.1 将正文、单元格、幻灯片画布及其专用右键和快捷键列入 Step 8A。澜阁前端列入 Step 9。TXT 正则逐逻辑行匹配，结果面板最多列出 1,000 个命中。全部替换遍历所有匹配行。Markdown 导出的 DOCX 保留标题、段落与基本文字样式，原生 Word 表格、图像、OMath、Mermaid 的对应对象转换尚未提供。

## 四道离线门禁

在 Windows 11 专业版 x64、Intel Core i5-13490F、32 GiB 内存、RTX 4060 上，使用 Rust 1.100.0 MSVC 执行。四份日志共计 0 条编译警告。按工作区测试的结果行汇总通过数。12 项默认忽略用例涉及交互桌面、外部 Office 样本或互操作环境，其中本次要求的写作编辑器微软拼音测试已单独执行。[门禁记录](../../target/acceptance/step7/gates.json)

| 命令 | 耗时（秒） | 退出码 | 证据 |
| --- | ---: | ---: | --- |
| `cargo fmt --all --check` | 1.647 | 0 | [日志](../../target/acceptance/step7/fmt.log) |
| `cargo check --workspace --all-targets --locked --offline` | 3.832 | 0 | [日志](../../target/acceptance/step7/check.log) |
| `cargo test --workspace --locked --offline` | 66.116 | 0 | [日志](../../target/acceptance/step7/test.log) |
| `cargo build --release --locked --offline -p wenlan-app` | 26.272 | 0 | [日志](../../target/acceptance/step7/release.log) |

11 月 27 日取证用的 Release 为 44,074,496 字节，SHA-256 为 `8571d4e4459e051393767438f244ef9dc447cfae18f9a7b68053dcea38c67b54`。本页双后端截图和写作编辑器 TSF 专项均使用此程序。

## Step 1–6 回归与专项实测

| 项目 | 方法及实测结果 |
| --- | --- |
| 微软拼音 TSF | 在真实前台窗口分别选中 Markdown、TXT 的“旧字”，用微软拼音替换。每个编辑器均记录 Start、Preedit 和一次 Commit。`Ctrl+S` 后文件为“甲你好乙”，一次 `Ctrl+Z` 再保存读回“甲旧字乙”，原件备份保留。专项 1/1 通过，耗时 6.87 秒。[整次运行](../../target/acceptance/step7/writing-ime-release.log) · [Markdown TSF](../../target/acceptance/step7/writing-md-tsf.log) · [TXT TSF](../../target/acceptance/step7/writing-txt-tsf.log) |
| SQLite 并发与持久化 | 连续四次执行文件绑定、草稿和全文索引并发压力测试。每次 8 轮，每轮 3 个文件绑定线程和 1 个 FTS 写线程。合计 32 轮、384 次草稿提交经重开回读，0 次 `SQLITE_BUSY`。[第 1 次](../../target/acceptance/step7/sqlite-stress-1.log) · [第 2 次](../../target/acceptance/step7/sqlite-stress-2.log) · [第 3 次](../../target/acceptance/step7/sqlite-stress-3.log) · [第 4 次](../../target/acceptance/step7/sqlite-stress-4.log) |
| 文件身份与保存冲突 | 回归覆盖跨窗口旧修订、保存前外部变更、冲突后另存、歧义编码预览取消、GB 系列与 Unicode 编码及行尾回存。文件中心专项覆盖置顶后改名、只读搜索保持最近顺序、按回收凭据核实身份后删除、关闭历史仍保留最近一次可恢复原件。[文件中心](../../target/acceptance/step7/center-test.log) · [工作区回归](../../target/acceptance/step7/test.log) |
| Markdown 与 PDF | 回归覆盖围栏隐藏、语言名、语法角色和主题对比度。查找包含未保存的文本，过期作业会取消。PDF 页面移动后，搜索仍选中对应字形。修复大文件取消时 `write_all` 遇 `Interrupted` 反复重试的问题，测试覆盖取消清理、同名目标保护及重试发布。[搜索](../../target/acceptance/step7/global-search.log) · [PDF 跳转](../../target/acceptance/step7/pdf-jump.log) · [完整回归](../../target/acceptance/step7/test.log) |
| Windows 剪贴板 | 2/2 通过。沿生产代码的格式写入路径收集字节，验证 `CF_UNICODETEXT`、`text/markdown` 和 CF_HTML 的 UTF-8 字节偏移，验证保留 Markdown 与纯文本两种粘贴结果、CRLF 和缩进。创建私有窗口站时 Windows 返回 `ACCESS_DENIED`，本项采用格式收集器回读。外部 Office 应用粘贴未作真窗验证。[专项日志](../../target/acceptance/step7/clipboard-formats.log) |
| 源码与资源 | 扫描 317 个工作区 Rust 源文件，`todo!()` / `unimplemented!()` 为 0。35 个生产 UI 文件中硬编码 UI 色值为 0。指定的四个文件中“本地草稿”“写回磁盘”等残词为 0。11 枚品牌 SVG 保留，`wenlan-model` 无外部依赖表，Git 差异空白检查通过。[源码审计](../../target/acceptance/step7/source-audit.json) |

v3.1 浅色代码背景 `#F6F8FA` 与指定注释灰 `#6E7781` 的对比度实算为 4.27∶1。保留主题原始色值，渲染浅色纸面时将灰色最小幅度调深至 `#6A737D`，实算 4.52∶1。四套纸面的注释对比度均有回归覆盖。

## 双后端真窗 PNG

在同一最终 Release 上分别指定 wgpu 与 `--software`（tiny-skia），每个后端均生成十张 1380 × 832 原生窗口 PNG。已逐张目视，并复核清单内的文件名、尺寸、字节数及 SHA-256。下列日志、图片及可执行文件位于本机被 Git 忽略的 `target/`。[截图清单及哈希](../../target/acceptance/step7/captures.json)

| 场景 | GPU | 软件 | 目视结果 |
| --- | --- | --- | --- |
| 首页 | [PNG](../../target/acceptance/step7/01-file-center.png) | [PNG](../../target/acceptance/step7-software/01-file-center.png) | 六类新建卡和最近文件共存，品牌区、格式图标及搜索入口可辨。 |
| Markdown | [PNG](../../target/acceptance/step7/02-markdown.png) | [PNG](../../target/acceptance/step7-software/02-markdown.png) | 五个标签、段落样式卡和正文居中，代码右下显示 Rust，编辑区隐藏围栏。 |
| TXT | [PNG](../../target/acceptance/step7/03-text.png) | [PNG](../../target/acceptance/step7-software/03-text.png) | 三标签与松烟墨灰文件按钮可辨，行号、编辑区和状态栏分明。 |
| PDF | [PNG](../../target/acceptance/step7/04-pdf.png) | [PNG](../../target/acceptance/step7-software/04-pdf.png) | 红色圆角文件按钮内文字居中，阅读区、缩略图和底部页码可辨。 |
| 文件 | [PNG](../../target/acceptance/step7/05-files.png) | [PNG](../../target/acceptance/step7-software/05-files.png) | 树、面包屑与列表分列，七个文件名前有对应格式图标。 |
| 设置 | [PNG](../../target/acceptance/step7/06-settings.png) | [PNG](../../target/acceptance/step7-software/06-settings.png) | 两项开关和常用目录操作完整可见。 |
| 备份 | [PNG](../../target/acceptance/step7/07-backups.png) | [PNG](../../target/acceptance/step7-software/07-backups.png) | 文件名、大小、校验状态、预览、导出和恢复操作均可读。 |
| Markdown 主题 | [PNG](../../target/acceptance/step7/08-theme.png) | [PNG](../../target/acceptance/step7-software/08-theme.png) | 四张色卡、选中边框与两种版宽清晰可辨。 |
| Markdown 右键 | [PNG](../../target/acceptance/step7/09-markdown-menu.png) | [PNG](../../target/acceptance/step7-software/09-markdown-menu.png) | 浮动快捷条、父菜单和级联子菜单均可见，子菜单与父项对齐。 |
| 未保存关闭框 | [PNG](../../target/acceptance/step7/10-close.png) | [PNG](../../target/acceptance/step7-software/10-close.png) | 文件名完整，Y、N、Esc 三个选项均可见，默认保存按钮突出。 |

## target 盘点

完成测试和截图后，逐文件累加 `target/` 下全部文件的逻辑长度，含增量缓存、预览副本和历次验收证据。共 **38,074 个文件，19,738,916,791 字节（18.383299 GiB），0 个 BMP**。

## 本机复现

在仓库根目录的 PowerShell 中执行。截图使用独立临时档案，下例另设输出目录，保留本次取证。TSF 专项需要已启用的微软拼音及可交互的前台桌面。

```powershell
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline
cargo test --workspace --locked --offline
cargo build --release --locked --offline -p wenlan-app

$env:WENLAN_IME_APP = (Resolve-Path 'target/release/wenlan-app.exe').Path
cargo test -p wenlan-app --test ime_windows desktop_writing_pinyin_replaces_and_undoes_in_real_markdown_and_txt --locked --offline -- --ignored --nocapture

$env:ICED_BACKEND = 'wgpu'
Start-Process -Wait -FilePath $env:WENLAN_IME_APP -ArgumentList '--capture-step7','target/acceptance/recheck-step7'
Start-Process -Wait -FilePath $env:WENLAN_IME_APP -ArgumentList '--software','--capture-step7','target/acceptance/recheck-step7-software'
```
