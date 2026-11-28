# Step 7 P0 实机稳定性复核

2026-11-28，北京时间。验收从普通 Windows 桌面启动程序，使用系统已知文件夹、原生文件窗口和独立测试档案。六种格式全部创建并打开，九份原始样本通过验后摘要核对，四个手工验收进程与两个拼音验收进程均正常退出。完整操作与样本留存情况见 [Windows 真窗原始验收记录](../../target/acceptance/p0-desktop-20261128/desktop-verification.md) 和 [最终桌面文件清单](../../target/acceptance/p0-desktop-20261128/folder-create-files.json)。上一版交互验收见 [11 月 27 日报告](STEP-7-ACCEPTANCE.md)。

## 问题与修复

| 实机现象 | 根因与处理 |
| --- | --- |
| 打开、保存或选目录后主窗像是卡死 | 原先 UI 线程等待 STA 线程 `.join()`，系统框也没有父窗口。现在所有入口通过 iced `Task::perform` 接收独立 STA 的结果，`IFileDialog::Show(Some(hwnd))` 绑定主窗口。重复操作只允许一个在途系统框，取消后恢复焦点。失败信息显示在可关闭的弹窗中。 |
| 点系统关闭、快速切换标签或处理空内容时可能退出 | 标题栏改为 `PostMessageW(WM_SYSCOMMAND)`。输入路由允许活动标签、选区、段落行和资源在处理过程中失效，空标签集合回到首页。保护空文稿、全选删除和空代码块的排版边界。PDF 不允许移除最后一页。GPU 缺图返回可处理的错误。 |
| 退出后无法定位原因 | 程序入口安装全局 panic hook，在 `%LOCALAPPDATA%\WenLan\crash.log` 追加 UTC 时间、进程、线程、panic 信息和强制采集的调用栈。两个隔离子进程关闭 `RUST_BACKTRACE` 后故意触发 panic，验证两条日志可以追加。真实用户档案没有用于故障注入。 |
| “桌面”“文档”或 OneDrive 项目被拒，正在写入的文件从列表消失 | Windows 路径检查读取 reparse tag，仅拒绝符号链接和目录联接。列表使用元数据，正常读取允许 `FILE_SHARE_WRITE`，云文件以通过身份验证的数据句柄读取。其他程序在读取时写入的情形通过分块快照处理，编辑器打开的字节与绑定的 SHA-256 一致。产生冲突时保留原件。 |
| 新建失败、漏后缀、系统已确认覆盖却再次报错 | 首页六张卡直接在 Windows 已知“文档”目录新建，保留已有文件并为重名加编号。文件夹内空白名或默认名也自动编号，显式输入的 `.TXT` 等后缀保留大小写。系统保存框同时设置 `SetFileTypes` 和 `SetDefaultExtension`。原生覆盖提示捕获所选文件的身份及摘要，发布前再次核对。用户选中确认后又被第三方改动的目标会报冲突。 |
| Office 标签只显示路径、大小和另存按钮 | DOCX 从文档结构生成分页，XLSX/XLSM 按工作表行列、缓存值、合并区及样式生成网格，PPTX 按幻灯片、母版及布局生成页面。三种预览都可切页、查看实际大小、另存原件和导出可搜索 PDF。修复新建 Word 空段落被排版器拒绝，以及窄纸面表格多输出空白页的问题。损坏的 OOXML 文件会给出文件名和错误。 |

## 真窗复现的中文 PDF 白页

桌面实测中，一份 2,350 字节的 PDF 能选择文字，纸面却是空白。该文件使用未嵌入的 `STSong-Light` 字体与 `UniGB-UCS2-H` 编码。独立 Poppler 渲染能读到“阅读验收说明”。在文澜中，文字层已正确解码这六个字，而瓦片渲染器选择了仅覆盖西文的替代字体。新实现让瓦片与文字层共同按 CID 字符集选择离线系统字体，并保留字体集合的字面索引。

| 同一文件的第 1 页 | 596 × 842 栅格结果 |
| --- | --- |
| 修复前 | 0 个非白像素，文字提取有 6 个字。[原始栅格](../../target/acceptance/p0-desktop-20261128/pdf-cid-before.png) |
| 修复后 | 859 个非白像素，逐字可读。回归另核对六个字形轮廓有别，防止空白方框假通过。[修复栅格](../../target/acceptance/p0-desktop-20261128/pdf-cid-after.png) · [独立对照](../../target/acceptance/p0-desktop-20261128/pdf-poppler-reference.png) |
| 内嵌 TrueType 对照 | 保留中英文与矢量图形，4,980 个着色像素。[对照栅格](../../target/acceptance/p0-desktop-20261128/pdf-embedded-after.png) |

若设备缺少可替代字体，阅读器会提示缺字型。文字层、批注、相邻页缩略图现在各自报告错误，已完成的正文瓦片可继续阅读。专项测试同时触发这三类故障，仍保留本页可见像素与缩略图。PDF 引擎专项 35/35、视图专项 11/11 通过。[字体回归](../../target/acceptance/p0-desktop-20261128/pdf-cid-regression.log) · [PDF 引擎](../../target/acceptance/p0-desktop-20261128/pdf-suite.log) · [局部失败回归](../../target/acceptance/p0-desktop-20261128/pdf-partial-scene.log)

## 最终构建

在本机 Windows 11 x64 / Rust 1.100.0 MSVC 上，四道门禁均以退出码 0 结束。四份日志中编译警告为 0。工作区测试 **467 项通过，0 项失败，13 项按声明忽略**。其中依赖真实 OneDrive 环境的检查另外显式运行通过。

| 门禁 | 命令 | 记录 |
| --- | --- | --- |
| 格式 | `cargo fmt --all --check` | [日志](../../target/acceptance/p0-desktop-20261128/fmt-final.log) |
| 全目标检查 | `cargo check --workspace --all-targets --locked --offline` | [日志](../../target/acceptance/p0-desktop-20261128/check-final.log) |
| 工作区测试 | `cargo test --workspace --locked --offline` | [日志](../../target/acceptance/p0-desktop-20261128/test-final.log) |
| Release | `cargo build --release --locked --offline -p wenlan-app` | [日志](../../target/acceptance/p0-desktop-20261128/release-final.log) |

最终程序为 **45,638,144 字节**，SHA-256 为 `F26C050D8E1EE960DB749962CF07CD9C1DC5009FC8808B83C909BCF5B8309464`。本轮 GUI 日志与 PNG 均在本机 Git 忽略的 `target/acceptance/p0-desktop-20261128/`。[程序](../../target/release/wenlan-app.exe) · [构建指纹](../../target/acceptance/p0-desktop-20261128/release-final.json)

## Windows 桌面操作

真实 Windows 已知目录分别为 `C:\Users\zhaod\Desktop` 和 `C:\Users\zhaod\Documents`。已有样本位于两处同名的独立子目录 `文澜验收-20261128-2203`。文件操作整套实测使用构建 `ED8EC03D…`，其中暴露的中文 PDF 白页在后续构建 `F26C050D…` 修复。[实机目录](../../target/acceptance/p0-desktop-20261128/run.json) · [样本指纹](../../target/acceptance/p0-desktop-20261128/fixtures.json) · [文件操作构建](../../target/acceptance/p0-desktop-20261128/final-release.json)

| 真实操作 | 结果 |
| --- | --- |
| 在首页分别新建 Word、Excel、PPT、PDF、Markdown、TXT | 6/6 生成文件并打开新标签，原有同名文件保留。新 Word 有空白纸页，Excel 可看行列，PPT 显示第一张幻灯片。[最近文件](../../target/acceptance/p0-desktop-20261128/final-14-created-recent.png) |
| 打开已有 DOCX、XLSX、XLSM、PPTX、MD、TXT、PDF | 除上述单独追踪的未嵌字型 PDF 外，各类在 `ED8EC03D…` 当场显示正文。真窗可切换 PPT 第一、二页。含宏工作簿展示业务单元格。嵌字型 PDF 也有真窗对照。[Word](../../target/acceptance/p0-desktop-20261128/final-09-open-word.png) · [XLSM](../../target/acceptance/p0-desktop-20261128/final-02-open-xlsm.png) · [PPT 第二页](../../target/acceptance/p0-desktop-20261128/final-04-open-ppt2.png) |
| 从桌面和文档打开 0 字节 TXT、MD | 两份文件都打开至可输入的空白编辑区。全删正文、空代码块由排版回归另行验证。[空 Markdown](../../target/acceptance/p0-desktop-20261128/final-07-empty-md.png) · [空 TXT](../../target/acceptance/p0-desktop-20261128/final-11-empty-txt.png) |
| 另存时省略后缀、替换同名文件，文件夹内确认替换 | 保存框补齐后缀。系统确认一次后即保存到目标，文件夹内新建的同名替换也成功。取消替换保留原件、输入大写后缀及空名自动编号另有消息级回归。[系统确认](../../target/acceptance/p0-desktop-20261128/final-13-confirm-overwrite.png) · [目录内确认](../../target/acceptance/p0-desktop-20261128/final-15-folder-replace.png) |
| 快速切换、连续关闭标签，反复取消打开、保存、选目录 | 真窗双向切换及连续关闭后仍能操作剩余标签。三个系统框取消后均能继续操作。诊断直接读取系统框 HWND 和 `GW_OWNER`。[原生窗口日志](../../target/acceptance/p0-desktop-20261128/final-dialog.log) |

### 最终 Release 的现场复测

在最终 `F26C050D…` 构建中，再到真实桌面验收文件夹从文件页逐个新建并打开六种文件，全部通过。DOCX 2,483 字节、XLSX 2,259 字节、PPTX 6,532 字节、PDF 340 字节，Markdown 与 TXT 均为可编辑的 0 字节文件。[真实桌面文件列表](../../target/acceptance/p0-desktop-20261128/folder-F26C-directory.png) · [实窗进程指纹](../../target/acceptance/p0-desktop-20261128/folder-create-release.json)

- 在最终构建 `F26C050D…` 重新打开同一份未嵌字体原件。第 1 页和左侧缩略图都显示“阅读验收说明”。再打开内嵌 TrueType 的对照件，其中文、中英混排和矢量图形均可见。[修复后的真窗](../../target/acceptance/p0-desktop-20261128/release-cid-fixed.png) · [内嵌字体对照](../../target/acceptance/p0-desktop-20261128/release-embedded-control.png) · [进程与 SHA-256](../../target/acceptance/p0-desktop-20261128/pdf-fixed-release.json)
- 从《汇报.pptx》的“文件 → 导出 PDF”实际导出到隔离的“文档”目录，再用文澜重新打开导出件。第 1 页显示“季度汇报／一季度计划与进展”，第 2 页显示“交付时间／预计十二月交付”。[导出入口](../../target/acceptance/p0-desktop-20261128/release-office-export-menu.png) · [第 1 页](../../target/acceptance/p0-desktop-20261128/release-office-export-page1.png) · [第 2 页](../../target/acceptance/p0-desktop-20261128/release-office-export-page2.png)
- 在同一进程连续执行三轮 `Ctrl+O`、`Esc`。日志记录三次 cancelled，系统框实际 owner 与主窗相符。取消后仍能翻页，随后正常退出。[连续取消](../../target/acceptance/p0-desktop-20261128/pdf-fixed-dialog.log) · [取消后翻页](../../target/acceptance/p0-desktop-20261128/release-after-3-dialog-cancels.png)
- 在最终 Release 单独运行微软拼音前台专项，6.81 秒通过。Markdown、TXT 各完成一次物理拼音 TSF 提交。保存读回“甲你好乙”，一次撤销并保存读回“甲旧字乙”，两份原件备份均保留。[真窗 TSF 日志](../../target/acceptance/p0-desktop-20261128/ime-final.log)

九份基准原件及补充的内嵌字体 PDF 均已核对 SHA-256。三份另存的 TXT 与原文逐字节一致。导出的两页 PDF 为 13,950 字节，独立提取到的正文与真窗一致。两轮首页新建的 12 份文件已按创建时间和哈希归入验收子目录，测试前就存在的“未命名.docx”保留在原位置。实机操作期间 `crash.log` 新增 0 字节。14 个以上标签时顶栏支持横向滚动，最右侧标签有时需要滚动才能看到。[原件与输出核查](../../target/acceptance/p0-desktop-20261128/postchecks.json) · [首页文件归档清单](../../target/acceptance/p0-desktop-20261128/created-files.json)

## 内容与存储验证

- Word 样本的 DOCX 和导出 PDF 可读回“往来函件验收”和后续正文。两份 Excel 样本（XLSX、XLSM）各 1 页，包含“项目”“金额”和“设备 1286”。演示文稿共 2 页，包含“季度汇报”和“预计十二月交付”。四份原件在验证前后 SHA-256 均相同。额外专项覆盖空白页、含图 Word 表格、公式与 OMath、带宏标记的工作簿以及多页 PPT。[样本回读](../../target/acceptance/p0-desktop-20261128/office-readback.log) · [预览专项](../../target/acceptance/p0-desktop-20261128/office-regressions.log)
- 存储专项 15 项通过，本地文件专项 16 项通过。真实 OneDrive 目录 `E:\OneDrive` 返回云标签 `0x9000701A`，只读枚举 17 项。独占占用和共享写入的文件用独立测试文件验证。受限条目或中途消失的条目不会阻断同目录的正常文件。四窗口抢同名额外连续运行 8 轮。[真实云目录](../../target/acceptance/step7/onedrive-readonly.log) · [存储专项](../../target/acceptance/step7/windows-storage.log) · [本地文件](../../target/acceptance/step7/windows-save-targets.log) · [重名竞争](../../target/acceptance/step7/untitled-races.log)
- 预览采用只读模式。Excel 使用文件中已保存的公式结果，缺少结果时显示公式。宏保持禁用。复杂图表、SmartArt、动画及部分浮动版式的呈现有限。CSV 由文本编辑器打开。旧版 Office 和 ODF 通过已安装的本地 LibreOffice 转换，缺少转换器时提示所需格式。共享读取的临时快照需要约一份原件大小的临时磁盘空间。
