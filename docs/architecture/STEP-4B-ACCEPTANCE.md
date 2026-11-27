# Step 4B · Word、演示与保留版式替换

验收对象为 `wenlan-ooxml` 的 DOCX、PPTX 适配器与 DOCX/XLSX/PPTX 原包替换。计算层、领域模型及 Cargo.lock 沿用已推送的 [Step 4A 基线](https://github.com/ZhaoZan010903/wenlan-office/commit/be92ac9af0a1845236c771f003c0ee96f8439020)。本步校核 OOXML 可编辑对象、整数几何、域、修订、时间线与解压字节。真实折行、分页和页域收敛由 Step 5C 校样。行号物理位置、全屏放映的逐帧效果和原应用最终互验归入 Step 8A/8B。[冻结架构 §7](STEP-0.md) · [基线矩阵](BASELINE-MATRIX.md)

## 读写入口与边界

| 入口 | 实现及边界 |
| --- | --- |
| `docx::Document` | 新建采用 A4（11906 × 16838 twip）、宋体五号（21 半磅）、上下 1440、左右 1803 twip。读入保留原包设置、关系 ID、字符和段落样式、段和节的顺序。几何采用 i64，1 pt = 12700 EMU，1 twip = 635 EMU。通过节、浮动对象、域和样式查询读取原生属性。 |
| Word 正文与审阅 | 支持编号、超链接、嵌图、表格横纵合并、分页、多节/分栏、首页/偶数/默认页眉页脚及前节继承、行号、页底色/边框。原生 OMath 连同源 XML 保存。TOC、REF、PAGE、NUMPAGES 及一般域保留指令、锁与缓存。脚注、尾注、跨段书签和重叠批注保留独立引用。跟踪编辑使用段末修订、原生插删和格式修订，支持接受/拒绝及事务撤销。 |
| `word_workflows::mail_merge` | 通过 4A CSV/TSV 读入器选取数据记录。普通域、由多个 run 组成的 MERGEFIELD、正文及表内字段可展开，值沿用缓存字形，换行/制表使用原生元素。每名收件人独立起节，重编号绘图和书签并重绑本地引用。成品解除模板的邮件合并数据源设置。模板有嵌套/锁定合并域、跨节模板或需要复制外部批注/脚注等资源时返回兼容错误。 |
| `word_workflows::{compare_packages,comparison_report,tracked_package_comparison}` | 输出原生三列对照表，可报告新增、删除、文本、格式、页面和不透明资源变化。同结构正文/表内普通文字支持带署名的可逆比较稿。段落对齐改变可写入 pPrChange。两个独立原包须验证相关部件一致才能生成修订稿。域中的结果、复杂对象、结构或附件发生不可逆变化时仍可生成对照表。[微软段落属性修订说明](https://learn.microsoft.com/en-us/office/open-xml/word/how-to-accept-all-revisions-in-a-word-processing-document) |
| `pptx::{DeckBuilder,Presentation}` | 新稿默认 12192000 × 6858000 EMU，读入实际页幅。页 ID 加页内对象 ID 标识动画目标。支持大纲、页序、备注、母版/版式/对象继承、独立形状/插图、局部字符及 Z 序。切入、淡化、定时换页、出现、淡入、擦除、飞入、旋转、运动路径均输出原生元素。逐段目标、直线和三次贝塞尔保存在时间线。未知或不可安全编辑的原生时间线保留原件。 |
| `replace::{preview,write_copy,save_copy}` | 从 OPC 关系图定位故事或工作表，回调报告所有命中的部件、段落/单元格、段内 UTF-8 偏移与上下文。跨普通字符 run 写入首个命中字形。支持正文、页眉/页脚、脚注/尾注、共享及内联字符串、幻灯片及备注。Word 域、OMath、修订、Excel 公式及受保护单元格均划出边界。共享字符串被可写格与保护格共用时，克隆条目并仅重绑定可写格。磁盘入口两次复核 SHA-256。签名包只读，目标副本必须为新路径，发布前验证 OPC 闭包。 |

## 固定提交逐例对照

原始提交为 [砚页 18992374c93e112b5106a53002bc267c2ca5d338](https://github.com/ZhaoZan010903/yanye-office/tree/18992374c93e112b5106a53002bc267c2ca5d338/test)。以下为 OOXML 语义和往返断言的对应关系。原网页的 Ribbon 可见性与 CSS 打印计数器等宿主交互分别归于原生桌面界面和分页步骤。

| 原 JS 用例 | 对应 Rust 测试及断言 |
| --- | --- |
| word #1 | `word_package::word1_*`，超链接内一个署名删除跨度覆盖两种字形 |
| word #2 | `word2_*`，跨格式和重叠批注，各自的开始/结束、作者及文本 |
| word #3 | `word3_*`，首页、偶数页、默认页眉页脚关系、页码/总页数域、前节继承 |
| word #4 | `word4_*`，新建包根关系、正文、样式、编号、纸型、字体与精确单位 |
| word #5 | `word5_*`，字号、字体、色彩、对齐、行距、起始编号、媒体、合并表格、分页及横向节 |
| word #6 | `word6_*`，跨字形查找位置、硬换行/段落分隔、作者设置边距下限 |
| word-revisions #1 | `word_revisions::revision1_*`，跨段删除、替换、两段粘贴、拆段、左右字形、撤销/重做、接受/拒绝 |
| word-revisions #2–3 | `revision2_*`、`revision3_*`，不支持的结构编辑整笔回滚。全文删除、单独段标和连续空段 |
| word-revisions #4–5 | `revision4_*`、`revision5_*`，撤回自己的新段标、他人署名保护与连续向前退格 |
| word-revisions #6–8 | `revision6_*`、`revision7_*`、`revision8_*`，段内撤销/重做、自己的连续候选文字、其他作者插入与格式修订 |
| slides #1–2 | `slides::baseline_1_*`、`baseline_2_*`，三级标题、列表、围栏内标题、独立页 ID、调序及备注和时间线归属 |
| slides #3–5 | `baseline_3_*` 至 `baseline_5_*`，文本框边界、精确 EMU、字号/颜色、双栏、主题、备注、可编辑形状及层序 |
| office-original 三格式 | `office_replace::original_desktop_three_archives_*` 及同文件的专项测试。将跨 run “旧名称”改为“新 & 名称”，核对首个 run 的样式、域/公式内容、媒体/嵌入对象、关系、部件集合及原件。另覆盖分片预览取消、UTF-16、签名、混用共享字符串与已有目标拒绝写入。 |
| 邮件合并、比较 | `word_workflows` 测试覆盖 CSV 中文及引号逗号、TSV、选取/重复记录、跨段书签和 REF 重绑、单元格内合并域、带样式及非 BMP 比较、可逆对齐修订、附件改变、实际生成并重新打开三个 Word 成品。 |

## 五份实物校样

输入均从相邻 `.toolchains/office10-samples` 只读打开。中间文件及原应用回读记录保存在忽略的 `target/`。

| 样本 | SHA-256 | 核验 |
| --- | --- | --- |
| 01-文字排版与原生公式.docx | `ea47140ed34fda6782c1400add0167ee4082287f552200e6a29acff426ea3096` | A4、四边 1440 twip、1 节、1 OMath、1 原生浮动框，位置 (2667000, 152400)、尺寸 (2032000, 609600) EMU。 |
| 02-邮件合并结果.docx | `774b24b87bff18820b76f9be03beb06211d2c5f40fb870a6aa6122e62675ca4a` | 2 节、2 OMath、2 浮动框，精确几何往返。 |
| 03-可接受或拒绝的比较修订.docx | `b6465dcb336010fb5b35cdc8bcabfd4cf33f53e504ab07996bf32d4e1084f3c4` | 各 1 次插入和删除。两份独立成品重读分别为 `Revised body`、`Original body`，未改部件逐项一致。 |
| 04-文档比较对照表.docx | `cc41672db9403cba141dcaf38bc00aac5d3d6b2e6420aeac86e3d2a47c208919` | 1 个原生 Word 表格。01–04 无修改保存均通过整包字节比较。 |
| 06-字符混排与母版.pptx | `8335c91ef5e112c7eafd8ff7dd3e58564ed0c59c26798795ad4db4df656f5378` | 首张 3 个 sp、7 个字符 run、1 棵 timing。改词与母版两处后，2 个段落效果、邻接样式和时间线保留，其余 24 个部件解压字节一致。 |

## 本机原应用回读

Office 随附的 Microsoft Open XML SDK 2.9.1.0 以 Office 2013 Schema 验证额外的合成 Word 文稿，结果为 0 个错误。该文稿含段末修订、段落属性修订、编号、横纵合并及脚注/尾注。WPS 演示 12.0 另行只读核验了两份演示成品，新建稿识别 6 个时间线效果，06 编辑稿识别 2 个效果并读回母版和改词。本机记录为 `target/step4b-word/schema-validation.log` 与 `target/step4b-ppt/*.wps.json`。

- Word 16.0.20625 在禁宏只读会话中打开文澜以 01 模板生成的邮件合并稿，报告 2 节、2 个 OMath、2 个浮动框、0 合并域。“林岚”“Li, Li”以及首框 (210, 12) pt、160 × 48 pt 均核对通过。Word 在两个独立只读会话内接受/拒绝两处修订，首段分别为 `Revised body` 和 `Word WPS Original body`。新生成的对照表有 1 表 2 行。本机记录为 `target/step4b-word/word-readback.json`。
- PowerPoint 16.0 正常打开新建动画稿，读取 6 个效果（对象模型 ID 为 1、10、22、2、61、149）和 3.5 秒自动换页。演示母版与备注母版分别关联独立主题部件。06 改词与母版编辑稿保留两个效果，中间词为 Approved、Georgia 32 pt，母版文字为“季度批准 WPS”。本机记录位于 `target/step4b-ppt/*.pptx.json`。
- 同一替换入口生成的 01/05/06 副本分别通过 Word、Excel、PowerPoint 16.0 只读回读。Word 保留 1 公式和 1 浮动框。Excel 读回 `BTT100000=文澜版式副本` 和打印标题 `$1:$1`。PowerPoint 读回“前缀 WenLan review 后缀”、3 对象和 2 个时间线效果。WPS 表格 12.1.0.29690 独立进程也读回同一单元格。这组三格式替换副本中的 DOCX、PPTX 的 WPS 回读暂待补验，当次自动化会话无法核实独立实例。WPS 对母版编辑稿与新建动画稿的回读结果单独记录在上方。记录位于 `target/step4b-replace/{native-read,wps-read}.log`。

## 离线复跑

启用开发 profile 后从空构建缓存离线复验，格式检查通过，全部目标编译 0 警告，工作区测试 243 通过、0 失败、10 忽略。按目录内文件长度累计，清理前为 33,914,623,915 B，仅恢复两套校样后为 106,690 B，重编并运行测试后为 3,928,081,408 B。

自 Step 5A 至 Step 8B，各步验收同时记录 `target/` 文件总字节数。离线冷编译使用的临时 `CARGO_TARGET_DIR` 在保留命令结果后立即清理。视觉证据保存压缩 PNG。下列 Step 4B 日志和成品目录是当次运行的位置，历史证据已在基线验收后清理，自动化可从校样重新生成对应成品。

2026-11-27 最终串行运行结果如下，所有命令退出码均为 0。

| 命令 | 本机结果 |
| --- | --- |
| `cargo fmt --all --check` | 无格式差异 |
| `cargo check --workspace --all-targets --locked --offline` | 0 警告，Cargo 报告 3.71 s |
| `cargo test --workspace --locked --offline` | 243 通过，0 失败，10 忽略，52.68 s |
| `cargo test -p wenlan-ooxml --locked --offline -- --include-ignored --nocapture` | 85 通过，0 失败，0 忽略，46.75 s |
| `cargo tree -p wenlan-ooxml -e normal --locked --offline` | 格式层仅使用两个内部 crate 和六个外部直接依赖。GUI 与 SQLite 均未进入依赖树。 |

显式运行的 85 项包括 4A 的 37 项和 4B 的 48 项。4B 包含 Word 文档/修订/Schema 22 项、邮件合并与比较 9 项、PPTX 10 项及三格式替换 7 项。默认忽略的十项中，七项为本次全量格式测试显式执行的实物用例，另外三项属于早期 Windows 输入法和 LibreOffice 探针。工作区 Rust 源码占位宏 0 处，格式 crate 的 unsafe 使用 0 处。验收输出位于本机 `target/step4b-evidence/`。

直接依赖的锁定版本为 `wenlan-model 0.1.0`、`wenlan-calc 0.1.0`、`zip 6.0.0`、`quick-xml 0.42.0`、`cfb 0.14.0`、`encoding_rs 0.8.35`、`sha2 0.10.9`、`tempfile 3.27.0`。`cargo tree -p wenlan-model -e normal --locked --offline` 仅列出模型自身。

从仓库根目录运行。显式格式全套同时启用 Step 4A 的实物测试，所以还需要相应的 VBA 和原生 Excel 校样。额外设置 `WENLAN_WORD_EVIDENCE`、`WENLAN_PPTX_EVIDENCE` 或 `WENLAN_REPLACE_EVIDENCE` 可保留对应的成品。

```powershell
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline
cargo test --workspace --locked --offline

$env:WENLAN_TEST_OFFICE_SAMPLES = (Resolve-Path '../.toolchains/office10-samples').Path
$env:WENLAN_XLSX_SAMPLE = Join-Path $env:WENLAN_TEST_OFFICE_SAMPLES '05-远端单元格与分页.xlsx'
$env:WENLAN_TEST_MACRO01 = (Resolve-Path 'target/step4a-fixtures/macro01.xlsm').Path
$env:WENLAN_TEST_EXCEL_NATIVE_OBJECTS = (Resolve-Path 'target/step4a-objects/native-excel.xlsx').Path
$env:WENLAN_TEST_EXCEL_RESAVED_OBJECTS = (Resolve-Path 'target/step4a-objects/excel-resaved.xlsx').Path
cargo test -p wenlan-ooxml --locked --offline -- --include-ignored --nocapture
cargo tree -p wenlan-ooxml -e normal --locked --offline
```
