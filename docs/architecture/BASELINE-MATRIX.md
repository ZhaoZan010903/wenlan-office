# 文澜 Step 0 · 功能与测试夹具对照

本表供后续步骤逐项验收。参考版本为砚页 `0.10.0`，提交 `18992374c93e112b5106a53002bc267c2ca5d338`。版本以该提交的 `package.json` 核定。本地参考目录的未提交改动未计入。表内「有样本」表示在这个快照中找到断言或已记录的外部回读，「新增」表示文澜必须自行建立验收证据。Step 0 为文档审阅，文澜的实现、往返与性能均待实测。[版本声明](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/package.json) · [产品规格](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/PRODUCT_SPEC.md) · [技术架构](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/ARCHITECTURE.md)

## 六类磁盘文件

各行的打开、写回、另存、备份共享 `wenlan-storage`。工作区草稿持久化和用户执行 Ctrl+S 写回磁盘是两次独立操作。下列 crate 名省略共同前缀 `wenlan-`。

| 类别 | 固定版本已有行为与证据 | 文澜重建、升级和验收 | 主责与步骤 |
| --- | --- | --- | --- |
| Word 页面与日常编辑 | 有样本。段落与字符样式、中西文字体、编号、超链接、图片、表格合并、分页符，分节横纵混排、分栏、首页/偶数/默认页眉页脚、各自的继承关系、页码与总页数、行号、页面底色和边框。新建默认 A4、宋体五号，上下 2.54 cm、左右 3.18 cm；外来文件使用其自身设置。 | 原生双向编辑后由 Word、WPS 核对可编辑结构与节属性。增加不等宽栏、连续节、奇偶页补页、实际折行行号及 PDF 行号比对。页面预览、打印、导出 PDF 用同一分页结果。原件普通域保留指令、锁定状态及缓存。 | ooxml 4，doc 5，app 8 |
| Word 审阅与引用 | 有样本。署名批注、重叠锚点、跟踪开关、跨段删除/粘贴与段末标记；接受/拒绝后可以恢复文字、段落对齐和字形。同一文本框几何、OMath、目录、脚注尾注、跨段书签、REF、邮件合并、差异对照表和同结构带修订比较稿有专门用例。 | 按原应用路径核验 A4、72 pt 边距和框偏移 (210, 12) pt、尺寸 160 × 48 pt；Word 识别一个原生公式；WPS 与 Word 可更新目录和跨段 REF。CSV/TSV 合并含中文与带逗号姓名。已有修订用例覆盖正文及同表格单元格内普通段落，含复杂域、跨节结构和不可安全改写部件须走兼容路径。 | model 1，ooxml 4，doc 5，app 8 |
| Excel 网格、公式与交换 | 有样本。稀疏单元格、多表、矩形选区与样式、行列增删、粘贴/填充、绝对/相对引用、排序筛选、冻结合并、下拉验证、条件格式、传统单元格批注、可在原应用再编辑的多系列图表及分页预览。旧表可寻址到 XFD1048576；同路径原应用校样检 BTT100000、C2=21、重复标题与横向纸张。CSV 有导入导出，旧磁盘扩展名白名单未列 CSV。 | 新增稳定 RowId/ColId、跨表 AST 与增量依赖计算、末行末列编辑/回滚/导出及大范围稀疏计算；以独立磁盘 CSV 打开、改写、另存和备份，保留编码、引号、尾随空字段及分隔约定。多表工作簿导出 CSV 时明确当前工作表和公式结果。 删除轴段的 tombstone 随撤销历史压实回收。仅当已越过撤销/重做与恢复检查点的保留边界、所有持久引用都已释放或转成稳定失效标记时才能回收，历史 ID 不复用。插行挤出末行或插列挤出末列时，整列/整行继承的默认空白样式不构成有效对象；实际值、显式局部样式、合并、批注和锚定对象仍须检查。 | model 1，storage 2，calc 3，ooxml 4，app 7 |
| Excel 透视、切片器与宏工作簿 | 有样本。多级行、一个列字段、一个值字段、多切片器，区分零/空、下钻字段、层级小计、行列总计、汇总源刷新顺序。Excel → WPS → 砚页 → WPS → Excel → WPS 用同一路径验证总计 62 → 76 → 78 → 140。宏工作簿读取普通常量、保留公式/样式/控件/宏，开放工程按模块偏移和项目代码页读源码。 | 加入原生透视缓存定义、缓存记录、切片器关系和可再次操作的图表验收。XLSM 只编辑普通常量并置重算标志；受保护工作表、公式、特殊元数据及透视结果受保护；带整包签名仅阅读。逐项比较未改部件解压字节，核验 `vbaProject.bin` 哈希；锁定工程保持原样，宏全程禁用。 | calc 3，ooxml 4，app 7 |
| PPT | 有样本。大纲生成、页序与备注、16∶9、母版背景与共享文字、局部字符富文本、插图/形状/图层、切入/淡化、定时换页、六类基础对象动画、段落播放、直线与三次贝塞尔自定义路径。两套原生应用可读取单词级修改、相邻字符格式、母版继承。 | 原生编辑、全屏逐次播放与 16∶9 PDF。按页和对象 ID 关联动画，重排后保留时间线。PowerPoint 视频抽查 76 帧：依次出现 0/1/2/3 段，运动终点右移页宽 47%、下移页高 6%；历史 WPS 记录覆盖时间线回读，其实际放映画面需另测。只修改一个词和母版时核对其余部件。 | model 1，ooxml 4，doc 5，app 8 |
| PDF | 有样本。离线页绘制、适宽/整页、缩放、缩略图、文本选区与按页全文查找、高亮/中文便签、旋转/调序/移除/提取/合并，编辑副本。Poppler 校样核对两页、第一页旋转 90°及可见高亮。 | 增加文档书签目录与目标定位；真实文字层、字体映射、旋转/CropBox 下的命中与高亮坐标、重组后的继承资源及批注页引用均需回读。既有输出副本工作流须保留，写回原件只有用户明确保存时经摘要与备份流程执行。 | pdf 5，storage 2，app 6 |
| Markdown | 有样本。可编辑阅读与虚拟化源码、块命令/子页、大纲、待办进度、专注/打字机、语法高亮、脚注多次返回、引用式链接/图片、相对资源、离线公式及 Mermaid/flow/sequence。Typora 同路径校样最后 739 字节，含 32 个 CRLF；修改相邻段落、视图切换和撤销另有回归。 | 以同一底稿双向投影；按最小原文区域改写，保留 frontmatter、未知围栏、混合行尾、段间空白；检验围栏失败后的源码修正、中文输入及重新渲染。语法高亮、公式、图形及字体资源须能随离线包使用。 Step 5 将 Markdown 数学和 Word OMath 映射至共用数学盒与 OpenType MATH 度量，使用同一字形与几何渲染。Mermaid 首批完整验证约定的常用子集：flowchart 的方向、节点形状、标签、分支、箭头和 subgraph；sequenceDiagram 的参与者、消息/返回、注释、激活及 loop/alt/opt。独立 flow、sequence 围栏继续沿用原夹具。其他图种、插件和未知语法保留可编辑原文并显示范围提示。 | doc 5，storage 2，app 6 |
| TXT | 有样本。UTF-8、UTF-16LE/BE、GBK/GB18030、BOM 与混合 CR/LF/CRLF、缺失尾换行、空行、搜索替换、跳行、书签、复制/移动/排序/去重；验证传统中文编码不可表示字符，支持撤销恢复原字节。 | 新增分段加载与 Piece Table、行索引、跨块查找与跨块字符解码；未知编码先预览选择。检测无法区分 GBK/GB18030 时标记歧义。以四字节映射、无 BOM、极长行和 100 MiB 压力样本验证原件写回、取消及备份。 | doc 5，storage 2，app 6 |

表格公式基线共 15 个函数，包括 `SUM`、`AVERAGE`、`COUNT`、`COUNTA`、`MIN`、`MAX`、`ABS`、`ROUND`、`IF`、`IFERROR`、`COUNTIF`、`SUMIF`、`COUNTIFS`、`SUMIFS`、`VLOOKUP`。Step 3 逐例比对值、类型和错误，覆盖短路分支、跨表引号、通配/近似匹配、结构调整、拷贝相对地址、循环与刷新失败原子性。旧实现设有 50,000 格公式范围与 120,000 格透视源上限，应另以大范围但低占用的样本验收新结构。[公式实现](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/src/modules/spreadsheet.js) · [透视实现](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/src/modules/sheet-pivot.js) · [CSV 扩展名](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/shared/file-formats.mjs)

| 格式路径 | 已有证据与文澜验收 | 主责与步骤 |
| --- | --- | --- |
| DOCX/XLSX/PPTX 保留版式替换 | 从磁盘版本预览命中，跨普通字符 run，避开域和公式，再以全新文件名保存。Word 检索普通正文段落、页眉、页脚、脚注和尾注；Excel 检索共享/内联字符串；PPT 检索幻灯片和备注。改前再核源摘要；数字签名文件禁止这一修改；未改 XML、媒体、嵌入对象、关系逐项对比解压字节。 | storage 2，ooxml 4，app 6–8 |
| DOC/RTF/ODT、XLS/ODS、PPT/ODP | 七种格式均有砚页本地转换回读记录；DOC/XLS/PPT 另有 WPS 和 Microsoft Office 同路径往返，核对粗体、`=A1*2` 的结果 42 和 18 pt 文本。RTF、ODT、ODS、ODP 增补外部逐项回读。LibreOffice 在独立临时配置中禁宏；可取消、超时后回收、失败不发布目标文件。XLS 输出前检查 65,536 × 256 兼容范围。 | storage 2，ooxml 4，app 6–8 |

原生回读记录、边界和格式路线以固定提交的文档为准。[本地办公兼容说明](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/LOCAL_OFFICE.md) · [Office 功能区与 0.10 往返记录](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/OFFICE_RIBBON.md) · [转换引擎](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/FORMAT_RUNTIME.md) · [保留版式替换](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/src/modules/office-original.js) · [保留原包的工作簿](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/src/modules/preserved-workbook.js)

## 五类离线创作应用

| 创作类型 | 参考资产 | 文澜验收 | 主责与步骤 |
| --- | --- | --- | --- |
| 电子文档 | 工作区项目/页面树、块命令、子页、任务和大纲，收藏、最近使用、移动、回收与恢复、搜索预览和导出 | 段落/块拥有稳定 BlockId，重排、撤销、移页和重启后引用仍能定位；断网创建含清单、子页及本地图的会议文档，按标题/正文找回并导出。 | model 1，storage 2，doc 5，app 7 |
| 电子表格 | 磁盘和工作区已有多表网格、公式、图表与打印设置 | 相同的稀疏存储和计算结果供工作区与磁盘编辑器使用。公式重算、交互滚动、远端编辑、切换图表和打印预览分别计时；工作区中导出 XLSX 后由其他应用重算。 | model 1，storage 2，calc 3，ooxml 4，app 7 |
| 多维表格 | 八种字段为文本、数字、单选、人员、日期、复选框、同表关联、公式。表格/看板/月历共享记录；按数值排序、拖卡改变分组；JSON 保留类型、视图及关联；CSV 和 XLSX 交换显示值。旧上限 64 字段、5,000 条记录。 | 增设多选标签，稳定 FieldId、RecordId、选项 ID；人员保存本机人名。旧默认字段 `title/status/due` 在不同文稿可重复，迁移按文稿映射并修正公式、分组和日期引用。三视图同一 ID；JSON 往返含关联及类型，CSV/XLSX 的二维值交换明示类型信息变化。 | model 1，storage 2，calc 3，ooxml 4，app 7 |
| 演示稿 | 文稿大纲生成、独立页/备注、形状和动画、离线放映、导出 | 从带三级标题及代码围栏的文稿生成演示；围栏内的标题字符留在正文。调序后核对页 ID、备注、动画目标和导出页顺序；在全屏、编辑面与 PDF 核对相同几何。 | model 1，ooxml 4，doc 5，app 8 |
| 流程图与白板 | 六种原形状为步骤、判断、起止、便签、文字、泳道；可用模板、手绘、缩放、拖动、标注连接，导出 SVG/PNG/JSON/Mermaid。旧连线按形状边缘计算端点；移动泳道会带动内容。 | 新增数据库图形、BPMN 图元与泳道、连接桩吸附、绕开障碍的正交线、对齐参考线、分组锁定。按 NodeId/EdgeId 核验移动、撤销、模板、删除节点和端点完整性；JSON 保留对象，SVG/PNG 检查高清边缘与裁切，Mermaid 检查拓扑、标签及泳道。 | model 1，storage 2，canvas 5，app 8 |

采购评审是原 PRD 的**本地 P1 场景**。其贯穿路径为供应商 XLSX → 项目预算 → 文档引用预算区 → 行动记录与流程节点 → 演示稿及输出快照。原记录说明可复制大纲和导出图片。文澜沿用这条本地流程作为集成验收。使用第一次导出金额 6,800 元、修改后手动刷新第二份 7,200 元、供应商文件摘要不变、重启后仍指向同一行动记录作为判据。Step 1 定义目标身份，Step 2 保存来源修订与反向引用，Step 7 验证文档、表格和记录，Step 8 验证节点、演示稿的手动刷新和两次导出的独立快照。PRD 中的多人共享、权限、实时光标是历史远期方向，本次范围为单机。[采购评审与 AC-01 至 AC-07](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/PRODUCT_SPEC.md) · [旧字段与视图](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/src/modules/database.js) · [旧画布模型](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/src/modules/canvas-model.js)

## 跨模块保存、界面与验收

| 项目 | 文澜保留项或发布验收 | 主责与步骤 |
| --- | --- | --- |
| 磁盘目录与草稿 | 用户授权目录内的枚举、建目录、移动、重命名、回收与最近文件；拒绝路径穿越、保留设备名和 junction 越界。保存前检查打开时 SHA-256，并发写只允许一个成功；覆盖前保存上一原件至 `file-backups`，可导出备份；另存检查目标重名与取消。菜单分别显示本机草稿状态与磁盘保存状态。 | storage 2，app 6 |
| 旧工作区与本地资源 | 兼容 `%APPDATA%/YanYe/workspace.sqlite`，旧版表及 text/TXT 增量、字段、历史 JSON 导入。测试含事务回滚、重复投递、迁移中断、退出前排空、写进程强杀后保留已确认修订；补充新库的稳定 ID、分块、中文短词检索和 WAL 回放。Markdown 相对图片、文件链接按源文稿位置与已授权根解析。 | model 1，storage 2，app 6 |
| 项目与交付 | 断网空配置创建五类文稿；页面移动和恢复后子页、关联、附件可找回。将磁盘文件转换成独立工作区文稿时确认导入范围，导出副本可由原生程序继续编辑。原 PRD 的项目备份携带依赖、缺件占位、复制导入时重映射包内引用，与数据迁移和文件中心单文件备份分别验收。 | model 1，storage 2，calc/ooxml/doc/canvas 3–5，app 6–8 |
| 双入口与键盘 | 文件中心/工作区树、多标签、状态栏、按格式显示图标与名称、窄窗、原生对话框。Ctrl+S 保存、Ctrl+Shift+S 另存、Ctrl+K 检索、Ctrl+F1 折叠 Ribbon，F10 后支持左右/Home/End/Esc，Ctrl+/ 切换 Markdown，F5/Shift+F5 从头/当前页放映。读屏可分辨同名文稿与磁盘文件。 | app 6–8 |
| 原生视觉与输入 | 全部界面经 Corporate Clean 语义主题映射。壳层 `#f8fafc`，内容面 `#ffffff`，悬停 `#f1f5f9`，激活底 `#eff6ff`，边框 `#e5e7eb`/`#d1d5db`，主/次/小字 `#0f172a`/`#64748b`/`#475569`，强调与交互 `#1e40af`/`#3b82f6`，状态 `#10b981`/`#f59e0b`/`#dc2626`。卡片与弹层 1 px 描边与轻阴影，模块色、焦点环、文字 AA ≥ 4.5∶1 以及整套主题替换分别测试。在独立的 Step 3.5 探针中，于同一 Windows 窗口验证 iced_wgpu 0.14 与 vello_hybrid 的同帧合成、微软拼音候选窗随滚动/缩放/跨屏跟随及单次撤销。通过后才能全面铺开 UI。IME 跟随失败即启用 Windows TSF 路径复测；GPU 合成失败单独修正设备、纹理和队列适配。 | model 1，doc 5，app 6–8 |
| 发布 | 在干净的 Windows x64 离线机器上，用安装版/便携 ZIP 分别运行；原生构建、启动、编辑、打印与 PDF 导出脱离 Node、HTML/DOM 及 WebView2。格式转换器的检测与缺失单列，安装/升级/卸载保留用户资料。 | app 6，8 |
| 压力和性能 | 参考基础机 4 核、8 GiB、集显、SSD、60 Hz、125% 缩放。冷/暖启动 P95 ≤3/1.5 s；普通与拼音输入 ≤50 ms，并发重任务 ≤80 ms；滚动帧间隔 P95 ≤20 ms，超过 33.3 ms 的比例 ≤2%。2 万非空格含 2,000 个公式的 XLSX 首屏 ≤2 s，局部重算 2,000 个受影响公式 ≤250 ms。1 万篇/10 万块搜索首批 ≤300 ms，可搜延迟 ≤2 s。1 万条 × 12 字段多维表首屏 ≤1 s、切视图 ≤300 ms；1,000 节点/1,500 边画布拖动 ≤50 ms。 | 各内核 2–5，app 6–8，8 总验收 |

另分别测 3 万字/10 表/5 图 DOCX 可编辑首屏 ≤2 s，100 页 PDF 首屏 ≤1.5 s、未缓存页 ≤500 ms，30 页 PPTX 首张 ≤2.5 s、缓存切页 ≤100 ms，1 MiB Markdown 首屏 ≤1 s、10 MiB TXT 首屏 ≤800 ms/跳行 ≤200 ms。压力样本使用 100 MiB TXT、200 页 Word、500 页扫描 PDF、5 万条多维记录和 5,000 画布节点。工作区提交 ≤1 s，典型 Office 写回 ≤2 s 并计入备份。记录 P50、P95、最大值、失败及超时，启动至少 20 轮、开档至少 30 轮、输入至少 200 次。历史发布包实测、基础机预算与文澜实测结果须分别存档。[性能与基准条件](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/PERFORMANCE.md) · [原始历史数据](https://github.com/ZhaoZan010903/yanye-office/tree/18992374c93e112b5106a53002bc267c2ca5d338/docs/benchmarks) · [文澜视觉基准](https://www.stylekit.top/zh/styles/corporate-clean) · [Ribbon 交互](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/OFFICE_RIBBON.md)

## 固定提交的测试清单

`test/` 中共有 82 个跟踪文件。其中 19 个 `*.test.mjs` 含 91 个顶层 `test(...)`，19 个 PowerShell 文件包含外部回读及帮助函数，另有 40 个顶层驱动/帮助模块和 4 个夹具文件。以下文件名相对于 `test/`。文件数量反映覆盖来源，不能替代断言通过率。[固定版本测试目录](https://github.com/ZhaoZan010903/yanye-office/tree/18992374c93e112b5106a53002bc267c2ca5d338/test)

### 19 个模型与往返测试文件

| 组别 | 文件名 | 检查对象 |
| --- | --- | --- |
| 工作区与磁盘（5） | `workspace.test.mjs`、`workspace-database.test.mjs`、`office-workspace.test.mjs`、`library.test.mjs`、`staged-writes.test.mjs` | 页面树、旧 schema、事务与配额恢复、文件冲突、已确认写入与重试 |
| Word 和演示（3） | `word.test.mjs`、`word-revisions.test.mjs`、`slides.test.mjs` | 批注、域、修订/段落标记、页序、备注与可编辑对象 |
| 电子表格（5） | `spreadsheet.test.mjs`、`sheet-rules.test.mjs`、`pivot-axes.test.mjs`、`sheet-pivot-refresh.test.mjs`、`pivot-vba.test.mjs` | 公式数值、结构变化、编辑区域、验证、透视、切片器、VBA 原包 |
| 阅读与写作（4） | `readers.test.mjs`、`pdf-edits.test.mjs`、`txt-history.test.mjs`、`writing-tools.test.mjs` | PDF 页与批注、TXT 编码/混合行尾、Markdown 原文与围栏 |
| 工作区创作（2） | `canvas.test.mjs`、`database.test.mjs` | 图形/端点/泳道、类型与同一记录跨视图一致性 |

### 19 个原应用脚本与帮助文件

| 组别 | 文件名 | 检查对象 |
| --- | --- | --- |
| 共用、旧格式及保留原包（4） | `microsoft-interop.ps1`、`wps-interop.ps1`、`format-native.ps1`、`original-native.ps1` | 外部创建→编辑→原程序回读、七格式转换、复杂模板文字替换 |
| Word（6） | `word-native-app.ps1`、`word-common-fields.ps1`、`word-line-numbers-native.ps1`、`word-objects-native.ps1`、`word-paragraph-native.ps1`、`word-reference-native.ps1` | 第一个文件管理独立后台自动化会话，其余文件验证普通域、行号、浮动形状/公式/比较/合并、段落修订、书签/引用 |
| 跨模块布局与页面（2） | `office-layout-animation.ps1`、`office-page-native.ps1` | 分节及动画、页面边框与底色 |
| 工作簿（3） | `pivot-roundtrip.ps1`、`sheet-large-native.ps1`、`workbook-native-rules.ps1` | 透视与切片器、远端单元格与打印设置、图表/验证/筛选/公式 |
| 演示与 PDF（4） | `presentation-native.ps1`、`slides-build-motion.ps1`、`slides-ribbon-native.ps1`、`slides-rich-master-native.ps1` | 形状和过渡、Poppler PDF 渲染、逐段放映、运动曲线、局部字符与母版 |

### 分步验收与对照记录

Step 3 的五份固定测试、20 个顶层场景、本地重算及三视图测量详见[计算内核验收对照](STEP-3-ACCEPTANCE.md)。

**细化后的夹具归属。** Step 3 核验稀疏表、公式、透视、分页、三视图和轴回收。Step 3.5 单独核验 GPU/CPU、字形同帧、Corporate Clean 和微软拼音/TSF。Step 4A 接收表格 OPC/CSV/VBA 夹具，4B 接收 Word/PPT 与保留版式夹具。Step 5A、5B、5C 分别接收 PDF、流程图、TXT/Markdown/Word 排版与导出夹具。Step 6、7 核验对应编辑器桌面会话。Step 8A 核验 Word/PPT/白板和 XPS 物理打印；8B 统一执行原应用互验、基准及离线安装和便携发布。各子步骤的交付范围见[架构确认点](STEP-0.md#8-确认点)。

### 40 个顶层驱动及 4 个夹具

| 组别 | 顶层驱动或帮助模块 |
| --- | --- |
| 桌面会话、文件及共用（11） | `desktop-session.mjs`、`desktop.mjs`、`files-desktop.mjs`、`format-desktop.mjs`、`office-08-desktop.mjs`、`office-desktop.mjs`、`office-layout-animation.mjs`、`office-ribbon-desktop.mjs`、`offline-desktop.mjs`、`original-desktop.mjs`、`tauri-desktop.mjs` |
| Markdown 与阅读（7） | `markdown-diagram-colors.mjs`、`markdown-fixture.mjs`、`markdown-native-interchange.mjs`、`markdown-reading.mjs`、`markdown-references.mjs`、`markdown-source.mjs`、`readers-desktop.mjs` |
| 性能（3） | `local-performance.mjs`、`office-performance.mjs`、`presentation-markdown-performance.mjs` |
| Excel（6） | `pivot-workspace.mjs`、`sheet-large-preview.mjs`、`sheet-print-range.mjs`、`sheet-release-grid.mjs`、`spreadsheet-desktop.mjs`、`workbook-workspace.mjs` |
| 演示、动画及 PDF（6） | `presentation-pdf-desktop.mjs`、`slide-timing-preservation.mjs`、`slides-build-motion.mjs`、`slides-motion-video.mjs`、`slides-ribbon-workspace.mjs`、`slides-rich-master.mjs` |
| Word 与写作（7） | `word-defaults-ui.mjs`、`word-desktop.mjs`、`word-line-numbers.mjs`、`word-objects-ui.mjs`、`word-paragraph-native.mjs`、`word-reference-ui.mjs`、`writing-tools-desktop.mjs` |

### 本机另存的六份实物校样

Step 0 在参考仓库旁的 `.toolchains/office10-samples/` 只读检查了以下文件。第一列按该目录中的现名列出。SHA-256 前缀用来辨认这次检查的副本，部件检查直接来自 ZIP 和对应 XML。这些本机校样未随本设计复制入库；本次没有在 Office 中重新播放或编辑。

| 文件 | SHA-256 前 16 位 | 本次实际读到的部件 |
| --- | --- | --- |
| 01-文字排版与原生公式.docx | `ea47140ed34fda67` | document.xml 有 1 个 OMath、1 个浮动 anchor、1 处节属性 |
| 02-邮件合并结果.docx | `774b24b87bff1882` | 合并输出有 2 个 OMath、2 个浮动 anchor、2 处节属性 |
| 03-可接受或拒绝的比较修订.docx | `b6465dcb336010fb` | document.xml 有 1 处插入修订、1 处删除修订 |
| 04-文档比较对照表.docx | `cc41672db9403cba` | document.xml 有 1 个原生表格 |
| 05-远端单元格与分页.xlsx | `0d3be3a182938c5f` | sheet1.xml 含 40,002 个单元格、1 个公式，dimension 为 A1:BTT100000，末端 BTT100000 有实体 |
| 06-字符混排与母版.pptx | `8335c91ef5e112c7` | slide1.xml 有 3 个 sp、7 个字符 run 和 1 个 timing 节点 |

仓库内的夹具为 `fixtures/markdown-interop.md`、`fixtures/v05/library.mjs`、`fixtures/v05/store.mjs`、`fixtures/v05/workspace-database.mjs`。后三项是历史实现，用来建立旧行为和生成旧数据。Office 原生校样多由脚本在新目录生成，再在同一路径连续保存。公开的 XLSM `macro01.xlsm` 由外部提供；基线记录其 `vbaProject.bin` 为 13,312 字节，SHA-256 为 `c2dc50d080e28605c6281c834bebb7cc62366d805f12afdb92bcbc3f35a7db27`。Excel 回读宏工程，WPS 在这份样本中验证的是单元格。文档中的 REA 证据号与截图可定位历史记录；重跑仍需相应样本、原应用与字体。[仓库内夹具](https://github.com/ZhaoZan010903/yanye-office/tree/18992374c93e112b5106a53002bc267c2ca5d338/test/fixtures) · [外部样本和回读记录](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/LOCAL_OFFICE.md)

Step 1–8 将输入、操作序列和期望结果迁成 Rust 测试及离线原生 UI 驱动，记下原测试名、快照提交、输入哈希、应用版本、字体和输出。每个实现步骤执行 `cargo check` 与 `cargo test --workspace`。Step 3 逐个比对全部相关公式/透视数值与错误断言。Step 4–8 对照部件、语义、版面和原应用回读，在有 WPS、Microsoft Office、Typora 或 Poppler 的独立验收机执行对应工作流；缺少外部程序记为待验。正式构建和普通离线使用只依赖产品公布的本地运行条件。[返回架构冻结方案](STEP-0.md)
