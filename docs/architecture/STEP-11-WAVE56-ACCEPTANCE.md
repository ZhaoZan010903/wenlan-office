# Wave 5.2 / Wave 6 本地验收 · W56-B

基线为 `4ad481b`。本轮把 W56-A 的菜单、图标和 PowerPoint 对象命令接入桌面端，并补齐 Excel 数据操作、工作簿持久化与 Word 节版式。截图和日志位于工作区的 `target/acceptance/step11-wave56/`，供联合复核。

## 交付矩阵

| 入口 | 可复核的操作 | 保存或交互证据 |
| --- | --- | --- |
| Excel 开始 | 插删行列、最适列宽、建表/复制/重命名/删除工作表、12 套样式、负数条件格式，窄窗展开「更多」 | 预设生成单元格样式。复制工作表为原生表格和图表分配独立标识，迷你图源指向新工作表。 |
| Excel 插入 | 以选区生成柱形、折线、饼图和条形图，拖动图表或右下角改变锚点。在指定格或列插入折线或柱形迷你图。另有原生表格、透视向导、超链接 | 解包检查 `xl/charts/`、`xl/drawings/`、工作表 `x14:sparklineGroups`、表格及关系。修改源值、撤销、保存、重开均有断言。 |
| Excel 页面 | 页边距、纸型、横纵向、设置/清除打印区域、缩放到一页、网格线与行列标。切换 5 套工作簿主题 | 打印与 PDF 使用同一分页投影。主题更新 OOXML 十个颜色槽、70 色选择器及绑定主题的单元格。显式 RGB 和主题字体保留。 |
| Excel 公式 | 7 类 52 个模板可直接进入编辑并选中参数。名称管理器可创建、修改和删除工作簿级及工作表级命名区域。Ctrl+反引号切换公式原文，F9 重算 | 复用现有 209 函数引擎。保存重开后验证名称作用域，局部同名定义优先于全局。视图切换保留文稿修订号。 |
| Excel 数据 | 从列头筛选、搜索、勾选、全选、排序与清除。双关键字排序。按指定列去重。按自定义分隔符分列。序列/数值校验及输入提示 | 检查 `autoFilter`、行隐藏状态和 `dataValidation`。分列预检目标格避免覆盖，分列和去重均能一步撤销。 |
| Excel 审阅与视图 | 新建、编辑、删除和前后跳转批注，角标及选中/悬停卡片。保护工作表。分页水印/分隔线、护眼、编辑栏、行列标、网格、聚光灯、冻结和 100% 缩放 | 读取回写后的批注和 `sheetProtection`。受保护工作表拒绝编辑。截图可核对分页、水印和批注卡片。 |
| Word | 格式刷、清除格式、字号、70 色字色/高亮、对齐、行距、缩进列表、正文/标题 1–3/引用、查找替换。页面布局支持边距、纸张、方向及分栏。视图支持标尺、大纲、护眼、页宽/整页 | 重开 DOCX 检查 `styles.xml`、段落 `pStyle/spacing` 及当前节 `sectPr`。跨节用例保留另一节和原有行号属性。小于 960 逻辑像素时尾部命令移入「更多」。 |
| PowerPoint | 开始和插入页均可插入柱形/折线/饼图、对齐对象、置顶和置底。切换、动画、放映使用左对齐分组 | 通过正式桌面命令保存、重开，检查三个 DrawingML 图表和图形 Z 序。实窗覆盖图表及现有 20 形状库。 |

## 新增回归用例

下表只计 W56-B 新增的 21 个测试。W56-A 的图标、共享菜单和 PPT 图表互验另计入工作区总数。

| 所在文件 | 用例数 | 独立断言主题 |
| --- | ---: | --- |
| `office/workbook/productivity/tests.rs` | 14 | ① 复制工作表的表格、图表、迷你图与重做 ② 原生多系列图表锚点、源值与撤销 ③ 两类迷你图、范围及回读 ④ 列头搜索、多选、清除与隐藏行 ⑤ 去重、分列及防覆盖 ⑥ 主次排序与表头 ⑦ 批注导航及无密码保护 ⑧ 受外部凭据保护的表拒绝解锁 ⑨ 主题引用、显式色、字体与二次保存 ⑩ 名称增删改及重算 ⑪ 局部同名范围与删除回退 ⑫ 序列/数值与输入提示 ⑬ 打印区域、网格和行列标 ⑭ 原生表格、超链接、透视与样式 |
| `office/workbook/grid/overlays.rs` | 1 | 125% 画布拖动和角点缩放换算为原生格坐标与 EMU 偏移 |
| `shell/tests/wave56.rs` | 5 | 七标签/函数参数及视图状态。主题、样式与撤销。Word 样式/行距/版式及视图。两端窄窗交互。PPT 三类图表、对齐及层级保存 |
| `wenlan-ooxml/src/docx/layout.rs` | 1 | 两节文稿分别编辑当前节，保留另一节及未编辑的节属性 |

## 双后端实窗索引

从同一 Release 可执行文件启动两个独立 Win32 测试桌面。GPU 采用 wgpu，`--software` 采用 tiny-skia。每帧的相邻 JSON 记录实际绘制器、窗口大小、缩放因子和进程号。标准窗口为 1280 × 780，窄窗为 880 × 780，本轮系统缩放为 100%。下列文件名在 [GPU 目录](../../target/acceptance/step11-wave56/gpu/) 与 [软件目录](../../target/acceptance/step11-wave56/software/) 各有一份。

| 场景 | PNG 文件名 | 观察位置 |
| --- | --- | --- |
| Excel 插入 | `excel-chart-sparklines.png` | E2:E5 四条折线与右侧两系列柱图同时可见，图表有选中边框及缩放手柄 |
| Excel 数据 | `excel-filter-list.png` | 列头下方的排序、搜索、带计数的勾选列表与应用按钮 |
| Excel 审阅 | `excel-note.png` | C3 右上角红三角，邻侧显示署名和中文批注 |
| Excel 公式 | `excel-function-category.png` | 财务函数菜单的名称、参数模板和说明 |
| Excel 视图 | `excel-warm-page-preview.png` | 暖纸、分页虚线、页码及可见状态复选框 |
| Excel 窄窗 | `excel-narrow-overflow.png` | 「更多」内可见行列、工作表和样式命令 |
| Word 开始 | `word-home.png` | 样式卡片、段落格式与文稿标题 |
| Word 行距 | `word-line-spacing.png` | 倍数选择浮层及其锚点 |
| Word 页面布局 | `word-layout.png` | 边距预设、纸张和分栏入口 |
| Word 窄窗 | `word-narrow-overflow.png` | 尾组入「更多」，样式和查找仍可用 |
| PPT 插入、形状、开始 | `ppt-insert-chart.png`、`ppt-shape-gallery.png`、`ppt-home.png` | 多系列原生图表、形状库、对象对齐和层级入口 |

## 实测门禁

工具链为 Windows gnullvm，Cargo 使用仓库锁文件与 D 盘工作区目标目录。

| 门禁 | 实际命令 | 结果与日志 |
| --- | --- | --- |
| 格式 | `rustfmt --edition 2024 --config skip_children=true --check <39 个变更或新增的 Rust 文件>` | 39 个文件通过，退出码 0。[格式日志](../../target/acceptance/step11-wave56/fmt.log) |
| 编译 | `cargo check --workspace --all-targets --locked --offline` | 退出码 0，零警告，Cargo 报告 1 分 48 秒。[编译日志](../../target/acceptance/step11-wave56/gate-check.log) |
| 测试 | `cargo test --workspace -j 2 --locked --offline` | 退出码 0，86 组测试汇总为 **614 通过 / 0 失败 / 15 忽略**，0 过滤。本轮新增 21 项全部通过。[测试日志](../../target/acceptance/step11-wave56/gate-test.log) |
| Release | `cargo build --release --locked --offline -p wenlan-app` | 退出码 0，零警告，Cargo 报告 3 分 58 秒。[构建日志](../../target/acceptance/step11-wave56/gate-release.log) |

本轮 15 项忽略项沿用测试自身的默认设置，涉及交互式微软拼音、Office 外部校样、LibreOffice 或云目录环境。四项正式门禁退出码均为 0。[汇总与新增测试逐名比对](../../target/acceptance/step11-wave56/results.json)

正式构建产物为 [wenlan-app.exe](../../target/release/wenlan-app.exe)。同一构建的 26 张 PNG 已逐一核对绘制器、尺寸、帧时间和图像内容。GPU 与软件同场景的 RGB 平均绝对通道差在 0–255 量程上为 0.8747 至 3.4466。[逐帧元数据和摘要](../../target/acceptance/step11-wave56/visual-check.json)

中间一次并行启动的测试构建遇到 Windows 正在执行同名测试程序的文件锁。最后一次工作区测试在上一轮进程退出后单独启动，表中数据取自该次完整运行。

2026-12-01 收口时，Release 文件大小为 66,002,432 字节，SHA-256 为 `8465e54fc6f3785edfdf7519991f6ce1111fba1994cad89866c0d62a734e731b`。工作区 `target/` 文件逻辑大小合计 33,981,730,123 字节（31.65 GiB），其中两后端 26 张窗口 PNG 共 3,351,631 字节，全目录扫描为 0 张 BMP。本轮修改的 Rust 文件扫描未发现 unsafe 代码块或 `todo!`、`unimplemented!` 占位。[源码及产物卫生检查](../../target/acceptance/step11-wave56/hygiene.json)

## 修改文件

| 目录 | W56-B 源码 |
| --- | --- |
| `crates/wenlan-app/src` | `office.rs` |
| `crates/wenlan-app/src/office` | `sheets.rs`、`word_edit.rs`、`workbook.rs`、`workbook/grid.rs`、`workbook/grid/overlays.rs`、`workbook/productivity.rs`、`workbook/productivity/{filter,forms,tests}.rs` |
| `crates/wenlan-app/src/shell` | `capture.rs`、`capture_gate.rs`、`capture_wave3.rs`、`capture_wave56.rs`、`tests.rs`、`tests/wave56.rs`、`view/editors/ribbon.rs`、`view/editors/ribbon/gate.rs`、`view/editors/ribbon/gate/wave56.rs` |
| `crates/wenlan-calc/src` | `print.rs` 的可见分页范围查询 |
| `crates/wenlan-ooxml/src` | `docx/layout.rs`、`xlsx.rs`、`xlsx/{book,projection,save,sheet,styles}.rs`、`xlsx/sheet/{extras,tables,writing}.rs`、`xlsx/styles/theme.rs` |

以上共 31 个 Rust 文件，另有本报告。`xlsx.rs` 的改动限于字段、构造默认值和类型导出。

## 兼容与复核边界

- 桌面端创建无密码工作表保护。外来工作表的凭据或复杂保护策略原样保留，界面拒绝解除。XLSM 的常量编辑继续遵循原件保护规则。
- 新建的阻断型数据验证会拒绝无效输入。外来工作簿仅提供提示的验证继续允许输入其他值。名称管理器本轮编辑单格和矩形引用。
- 筛选结果使用 Excel 标准的行隐藏位。文澜另外记录同时被手工隐藏的行，以便保存、重开及清除筛选后仍能恢复作者的选择。外来文件只提供一个隐藏位时，无法反推出两种隐藏原因的完整历史。
- 分列预检最多十万个输出格。去重检查选区大小及合并。图表绘制使用作者的系列数据，有限的标签空间会截短分类名，原生工作簿保留完整名称。
- 本轮证据来自文澜真实窗口、原包结构检查与保存后重开。更换物理显示器、125% 真机微软拼音试打及外部 Office 的人工视觉复核沿用独立验收记录。
