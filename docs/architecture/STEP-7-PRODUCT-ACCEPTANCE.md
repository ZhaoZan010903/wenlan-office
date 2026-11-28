# Step 7 产品逻辑与桌面交互复核

本轮在 Step 7 P0 本地工作区上修订首页、文件管理和编辑器。Step 6 封口提交为 `6b19f25828f57cfb1d6346ce7d5976e0b69ed249`。[当前设计规范](../design/UI-DESIGN.md) · [上轮 P0 基线](STEP-7-P0-ACCEPTANCE.md)

## 正常入口与保存行为

| 用户操作 | 结果 |
| --- | --- |
| 首页卡片、标题栏「+」或 Ctrl+N | 提供 Markdown、TXT、PDF 三种可编辑格式。Markdown 和 TXT 即时打开未命名标签。PDF 沿用系统「文档」目录中的自动编号新建。 |
| 在未命名标签输入、切换标签、搜索 | 正文留在内存，可通过 Ctrl+K 找到。首次保存前，文档目录和最近使用列表均无新增文件。 |
| 首次 Ctrl+S 或另存 | 系统选择器异步返回保存目标。保存成功后，原标签关联该文件，保留光标和撤销记录。后台保存只确认发起时的修订。期间追加的文字继续留在编辑器。 |
| 关闭未命名标签、退出应用 | 空白未改可直接关闭。有修改时可保存并关闭、丢弃或取消。取消系统保存框后保留标签。保存过程中遇到同名竞争或目标变更，可保留正文重试。 |
| 文件页「+ 新建文件」 | 在当前目录按指定名称创建，支持空名自动编号、大小写扩展名和确认替换。文件夹浏览时，标题栏的全局「+」仍可新建内存稿。 |
| 最近打开、最近使用、当前目录 | 两个最近列表单击打开。当前目录单击选中、双击或 Enter 打开，可按文件名筛选。Word、Excel、含宏工作簿和 PPT 均从打开入口进入只读内容预览。 |

## 文件、备份与设置

桌面、文档、下载、盘符和临时选择的文件夹有独立的浏览位置。只有收藏操作才添加常用文件夹。导航行全宽左对齐，面包屑首项返回该浏览根。文件夹菜单收起置顶和历史备份，不支持的文件格式有可见提示。

在设置移除收藏后仍留在设置页。仅由收藏授予的根随收藏移除。以独立浏览入口访问同一路径时，取消收藏仍可保留浏览位置。Markdown 默认主题会同步到已打开的 Markdown 标签。

从主频道「备份」查看全部文件，从文件右键查看单文件历史。行内给出路径、时间及按 `(FileId, SHA-256)` 隔离的校验结果。新版本记录备份时间。旧版本缺少这一字段时显示并注明归档文件时间。无可用时间时显示「时间未记录」。

## 编辑器与快捷键

| 场景 | 本轮变更 |
| --- | --- |
| 首页与侧栏 | 首页保留 56 px 主频道栏。Ctrl+Shift+B 控制当前场景的辅助侧栏。超宽多标签在标签区裁剪，切换时活动标签滚入视野。 |
| Markdown | Ctrl+B、Ctrl+I、Ctrl+U 分别设置加粗、斜体、下划线，支持取消和撤销。空文档、连续空行的光标位于行首。代码正文与代码底栏连续绘制。 |
| Ribbon 与悬浮菜单 | 开关反映实际状态，右侧按钮和 Ctrl+F1 均可收展。折叠时点击底栏「主题」直接打开主题画廊。悬浮条提供动作提示，脚注使用 Windows 字体支持的图标，级联菜单共边。F1 可查当前快捷键。 |
| PDF | 快捷栏恢复撤销和重做，状态跟随批注和页面操作的历史。 |
| Office 只读预览 | 状态栏显示当前内容位置。滚轮可翻页，触控板细小位移先累计。页图在后台绘制，仅最新的请求可更新当前页面。含宏工作簿在预览区单独显示带内边距的提示。 |

## 四道离线门禁

| 命令 | 结果 | 耗时 |
| --- | --- | ---: |
| `cargo fmt --all --check` | 通过 | 1.68 秒 |
| `cargo check --workspace --all-targets --locked --offline` | 通过，0 警告 | 4.77 秒 |
| `cargo test --workspace --locked --offline` | 478 通过，0 失败，13 项默认忽略 | 78.15 秒 |
| `cargo build --release --locked --offline -p wenlan-app` | 通过，生成 45,731,328 字节的 Windows 可执行文件 | 46.83 秒 |

四道门禁依次运行。实窗、双后端截图与微软拼音均使用 SHA-256 为 `02C2F06E0AD0CBFC66B00F159954CC17F7E3308AA4D65BA7F5EB44A4B5417725` 的 Release。[门禁退出码与时间](../../target/acceptance/step7-product-20261128/gates.json) · [全部测试输出](../../target/acceptance/step7-product-20261128/03-test.log) · [测试计数](../../target/acceptance/step7-product-20261128/test-counts.json)

## 专项验证

- **真实输入法**。在 Windows 前台用微软拼音向 Markdown、TXT 各提交一次中文，保存后都读回「甲你好乙」，撤销一次再保存都读回「甲旧字乙」，均保留原件备份。此项为默认忽略的交互专项，本轮另行执行通过，用时 6.25 秒。[TSF 日志](../../target/acceptance/step7-product-20261128/ime-final.log)
- **真实云目录**。另行执行 Windows 目录专项，读到 OneDrive 根标签 `0x9000701A`，枚举 17 个条目，读取用户文件内容 0 次。其他依赖外部样本或交互环境的默认忽略项沿用项目设置。[云目录日志](../../target/acceptance/step7-product-20261128/cloud-directory.log)
- **导航与历史**。定向回归覆盖目录筛选、导航来源、取消收藏后的独立浏览位置和备份时间。相同摘要的不同文件分别校验。[导航回归](../../target/acceptance/step7-product-20261128/file-center-navigation.log) · [旧备份时间回归](../../target/acceptance/step7-product-20261128/file-center-historical-time.log)
- **源码与图标**。工作区 8 个 crate 的生产源码中，裸 `.unwrap()` 和 `unreachable!()` 均为 0。354 个 Rust 源文件（含仓内 vendor）中的 `todo!()`、`unimplemented!()` 为 0。38 个产品 UI 源文件的硬编码界面色为 0。应用源码中「澜阁」「本地草稿」「写回磁盘」为 0。11 枚 SVG 均可解析并可在嵌入分支中定位。[源码审计](../../target/acceptance/step7-product-20261128/source-audit.json) · [生产路径扫描](../../target/acceptance/step7-product-20261128/production-unwrap-scan.txt)

## 真窗复核与截图归档

最终 Release 通过 wgpu 和软件渲染各拍摄一套 1380 × 832 的原生窗口图像，每套 10 张。另用相同 SHA-256 的独立进程恢复七个样本标签，保留了双页 Word 文档第 1 页的真窗截图。21 张原图和 2 张索引图已打包在 `docs/architecture/evidence/`，压缩包内每张图均按清单回读验证 SHA-256。压缩包为 2,574,161 字节，SHA-256 为 `83248AF59596ED56239103C49B0893A152D5467954F6AC82F52FAD39E76201E5`。[截图归档](evidence/STEP-7-PRODUCT-PNG.zip) · [逐图哈希](../../target/acceptance/step7-product-20261128/png-manifest.json)

| 取证画面 | 原图核对结果 |
| --- | --- |
| 首页、文件、设置、备份 | 首页显示三张卡片和主题色打开按钮。目录页能读到位置高亮、面包屑、名称筛选框和文件行。设置页保留文件夹路径。两种后端均能读到备份路径、日期时间和校验结果。[GPU 总览](../../target/acceptance/step7-product-20261128/gpu-index.png) · [软件渲染总览](../../target/acceptance/step7-product-20261128/software-index.png) |
| Markdown、TXT、PDF | 代码正文到脚栏在相同位置连续 38 个采样像素均为 `#F6F8FA`。TXT 行号和状态栏清晰，PDF 中文正文、缩略图、页码与缩放可读。[Markdown](../../target/acceptance/step7-product-20261128/gpu/02-markdown.png) · [TXT](../../target/acceptance/step7-product-20261128/gpu/03-text.png) · [PDF](../../target/acceptance/step7-product-20261128/gpu/04-pdf.png) |
| 主题、级联菜单、关闭框 | 四张色卡、共边的两级菜单和「脚注」图标可见。两个后端均完整显示三个关闭选项。[主题](../../target/acceptance/step7-product-20261128/gpu/08-theme.png) · [右键菜单](../../target/acceptance/step7-product-20261128/gpu/09-markdown-menu.png) · [关闭框](../../target/acceptance/step7-product-20261128/gpu/10-close.png) |
| Word | 独立 Windows 窗口已从本机「文档」验收子目录恢复样本，显示 Word 正文和第 1 / 2 页状态。[Word 原图](../../target/acceptance/step7-product-20261128/manual-office-word-page1.png) · [会话记录](../../target/acceptance/step7-product-20261128/right-release.json) |

**实机停点。** 物理 Esc 在 Word 第 1 页停止了桌面操作，验收窗口已留在原处。最终版的 Word 滚轮翻到第 2 页、Excel/PPT 切页、未命名稿首次保存与取消、最近与文件夹的单/双击、收藏和备份筛选、设置联动、悬浮条操作和超宽标签仍缺完整手动复测。这些路径的消息处理、状态或渲染回归见测试日志。系统选择器由测试替身提供用户选择，实际文件发布使用真实文件与 SQLite。[工作区回归](../../target/acceptance/step7-product-20261128/03-test.log)

## 构建产物盘点

北京时间 2026-11-28 23:15:52 按逻辑长度统计，`target/` 含 54,316 个文件，共 **27,815,210,879 字节，0 个 BMP**。该数字含历次构建及验收证据。本轮提交状态为本地工作树，历史 P0 验收记录保留。


