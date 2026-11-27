# Step 4A · 本地表格文件交换与原包保留

`wenlan-ooxml` 提供通用 OPC 包、XLSX、XLSM 保留编辑、只读 VBA 和独立 CSV/TSV。领域模型保持纯 std。格式层的直接依赖为 `wenlan-model`、`wenlan-calc`、zip 6.0.0、quick-xml 0.42.0、cfb 0.14.0、encoding_rs 0.8.35、sha2 0.10.9 和 tempfile 3.27.0。图形呈现与数据库位于其它工作区成员。

## 读取与保存

- `opc::Package::open(Read + Seek, Limits)` 分块计算 SHA-256，将输入固定为本机私有临时副本。先检查中央目录、成员数量、尺寸和解压比，再验证内容类型、XML 深度、关系目标及 XML 引用。外部关系仅记录 URI。默认预算为原包及累计展开各 2 GiB、单部件 256 MiB、中央目录 16 MiB、32,768 个成员、深度 128、解压比 2048。调用方可显式指定预算。
- `Package::part` 提供原始解压流，`xml_part` 提供解码后的 XML 流。`Parts::stream` 适用于较大输出。`Parts::finish` 和 `Package::rewrite` 在独立临时文件中生成并验证完整结果，再向输出流交付。未改原包可以逐字节复制。`verify_unchanged` 比较未触碰部件集合及各部件的解压字节。
- `xlsx::Spreadsheet` 支持新建表格、从 OPC 读取、投影到计算引擎和写出。编辑已有普通 XLSX 时，用已绑定摘要的原包执行 `save`；只改常量可走原包补丁。已知结构与原始扩展无法安全合并时返回显式错误。XLSM 保留编辑须有原件和匹配的摘要，签名工作簿只读。VBA 工程只解压、解码和展示开放模块，锁定工程保留原件。
- `csv::visit` 按记录回调，`csv::Document` 支持编辑后写出。保留编码、BOM、分隔符和各记录结束符，按字段内容生成等价引号。无 BOM 时可指定编码。未指定编码时先识别有明确交替 NUL 和分隔符特征的无 BOM UTF-16，再全流验证 UTF-8，失败后按 GB18030 读入。含糊的 UTF-16 及需要保持 GBK 名义编码的文件可显式指定。`Document::read_auto` 基于最多 64 KiB、8 个逻辑记录，在引号外识别逗号或制表符。向 GBK 写入不可表示字符会返回错误。`csv::export_sheet` 指定 SheetId 和矩形，重算后按行输出值。

## 固定基线对照

下列编号对应砚页 v0.10.0 的 [固定提交](https://github.com/ZhaoZan010903/yanye-office/tree/18992374c93e112b5106a53002bc267c2ca5d338/test)。其中 spreadsheet、sheet-rules、pivot-axes 共五项是从 Step 3 移交的文件断言。

| 原始用例 | Rust 验收与实测内容 |
| --- | --- |
| spreadsheet #3 | 合并 B3:D5、B3 字体/字号/颜色与填充、对齐、列宽 24.5、行高 44、H8 数字格式及冻结窗格往返 |
| spreadsheet #5 | 单元格边框、下划线、删除线、垂直对齐、数字格式和显式空白样式 |
| spreadsheet #9 | PK 头、重名工作表导入重命名与跨表公式重绑定、结果 17、前导零文本 001、坏包拒绝 |
| sheet-rules #3 | 可编辑 DrawingML 双系列图表的引用/颜色/数值、多区间列表验证、超长范围 D2:D1048576、筛选值和条件格式 |
| pivot-axes #1 | 多级行、列轴、紧凑布局、类型化切片选择、0 与空白、过期成员与报告刷新，校核 50 / 20 / 32 |
| pivot-vba #1–3 | CP936、UTF-8、MODULEOFFSET 与锁定工程；透视汇总、均值切换与缓存记录；XLSM 原包常量修改、拒绝编辑公式与透视结果、空补丁整包字节恒等 |
| office-original 表格边界 | SHA 不符、缺少绑定原件、签名路径/关系、工作表保护、数组及共享公式覆盖、元数据、合并区内部、表头/汇总和计算列 |
| OPC / CSV 专项 | 缺失或越界关系、损坏的 ZIP/XML、预算、快照与原文保留。逐编码核验嵌入 CRLF、引号、末尾空字段、UTF-16 大小端及非法输入诊断 |

## 外部实物与原应用

- 相邻校样 `.toolchains/office10-samples/05-远端单元格与分页.xlsx` 的 SHA-256 为 `0d3be3a182938c5f8f388bbf8c66b4053793e7b829bd22132710aaddbf8e5ed1`。按顺序读入 40,002 个有内容的单元格，核对公式 `=A2+B2`、BTT100000 的共享字符串“砚页回存”、打印区域 A1:D132、标题第 1 行、横向 A4 与缩放/分页设置。写出后重新读取并比较稀疏单元格和打印配置。
- XlsxWriter 公开样本的原包 SHA-256 为 `09c35d1580eb6d7e678ba8249cdd1cbc0bd245fbb0eed8794981728715944736`。读取到 Module1、ThisWorkbook、Sheet1 三个模块。改写 A1、B3、C4 后，10 个部件中仅工作簿与目标工作表发生变化，其余 8 件逐项一致。`vbaProject.bin` 为 13,312 字节，SHA-256 为 `c2dc50d080e28605c6281c834bebb7cc62366d805f12afdb92bcbc3f35a7db27`。独立 Excel 进程强制禁宏、只读打开成品，报告文件格式 52、HasVBProject 为真，读到 321、“文澜原包互验”、17。[XlsxWriter 固定样本](https://github.com/jmcnamara/XlsxWriter/blob/47afb63a79bb89a2c291c982cd9301e10d0be214/xlsxwriter/test/comparison/xlsx_files/macro01.xlsm) · [微软模块流规范](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-ovba/c66b58a6-f8ba-4141-9382-0612abce9926)
- Excel 16.0 与 WPS 表格 12.1.0.29690 均打开文澜生成的原生图表、透视表与可见切片器。互验件有 1 图、4 系列、2 个行轴、1 个列轴、4 条缓存记录、1 个切片器缓存和 1 个切片器。Excel 正常打开，修改系列名和源值、刷新透视后汇总从 50 变成 60；清除切片器后为 37。Rust 反向读取 Excel 自产件与 Excel 另存件，核对系列名和汇总值。WPS 只读打开验证对象和初始汇总 50。交互数据、报告和样本保存在本机忽略目录。

## COUNTIF 与 COUNTIFS

同机 Excel 16.0.20625.20108 和 WPS 12.1.0.29690 对 2 个函数 × 8 种条件 × 7 类值实测 112 项，两者结果相同。`COUNTIF(真空白,0)` 返回 0，数值 0 与文本“0”在等于 0 时各返回 1。对真空白，`"<>0"` 返回 1，`">=0"` 返回 0。公式返回的空字符串在数值相等条件下也返回 0。SpreadsheetML 同时保存公式与可选缓存，函数结果以上述原应用重算为依据。另以空单元格引用作为条件参数，对 5 类值、2 个函数在两个原应用中逐格复测。此时条件按数值 0 处理，与显式空字符串条件有别。详见本机 `criteria-reference.csv`。

普通文澜工作区通过 `FormulaBook::from_model` 继续采用砚页的比较规则，历史工作簿的局部重算保持兼容。OOXML 的计算投影通过 `from_excel_model` 采用实测的 COUNTIF/COUNTIFS 数值条件规则。回归断言分别校核两种入口。`target/step4a-evidence/excel-countif.csv` 与 `wps-countif.csv` 记录逐格真机结果。

## 互操作边界

- 原包内与变更无关的 ZIP 部件按解压字节原样保留。在普通工作表中，公式、样式、规则等可定位修改使用原始 XML 区域。删除含未知扩展的对象、修改无法安全拆分的富文本或受保护区域等操作显式返回冲突。已绑定 FileId 的读入接口用于在外部包变化前后稳定识别工作表及其轴。
- 新建图表支持柱形、条形、折线和饼图。原生透视及切片器针对工作表源，支持多行字段、一个列字段和一个值字段。OLAP、数据模型、时间线与跨报告共享切片器等进入原包保留路径。原生图表/透视缓存预算为每部件 16,777,216 个类型值。计算引擎支持 Step 3 的函数集；读取公式文本和已保存的缓存值不要求本地能够计算所有 Excel 函数。
- VBA 原包核验与源码读取相互独立。受限写回以整本重算标志通知原应用刷新跨表依赖，同时清除已编辑工作表内的旧公式缓存。工程源码提取需要开放工程及受支持的代码页，VBA 部件默认预算为 64 MiB。

## 本机复现

2026-11-27 在本机运行下表命令，退出码均为 0。工作区默认跳过的六项包括三个本步外部校样用例；最后一行显式运行了这三个用例。

| 命令 | 实际结果 |
| --- | --- |
| `cargo fmt --all --check` | 通过，无格式差异 |
| `cargo check --workspace --all-targets --locked --offline` | 通过，0 条编译警告，8.18 s |
| `cargo test --workspace --locked --offline` | 199 通过，0 失败，6 忽略 |
| `cargo test -p wenlan-ooxml --locked --offline -- --include-ignored --nocapture` | 37 通过，0 失败，0 忽略 |

本轮测试构建读取 40,002 单元格校样耗时 1.13 s，新建导出 1.75 s，重读 2.34 s。独立的保留原包修改、重读并逐项核验未改部件合计 17.73 s。完整测试输出位于本机 `target/step4a-evidence/workspace-final.log` 和 `ooxml-final.log`。

先运行工作区门禁，再显式开启需要外部实物的格式测试。两个 `objects` 校样分别来自 Excel 自产与 Excel 重新保存。路径在 Git 忽略的本地目录下。

```powershell
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline
cargo test --workspace --locked --offline

$env:WENLAN_XLSX_SAMPLE = (Resolve-Path '../.toolchains/office10-samples/05-远端单元格与分页.xlsx').Path
$env:WENLAN_TEST_MACRO01 = (Resolve-Path 'target/step4a-fixtures/macro01.xlsm').Path
$env:WENLAN_TEST_EXCEL_NATIVE_OBJECTS = (Resolve-Path 'target/step4a-objects/native-excel.xlsx').Path
$env:WENLAN_TEST_EXCEL_RESAVED_OBJECTS = (Resolve-Path 'target/step4a-objects/excel-resaved.xlsx').Path
cargo test -p wenlan-ooxml --locked --offline -- --include-ignored --nocapture
```
