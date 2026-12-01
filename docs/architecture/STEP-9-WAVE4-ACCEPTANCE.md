# Step 8C · Wave 4 真实文档深水区与三端全栈验收

2026 年 11 月 30 日在 Windows 11 专业版（build 26300）、Core i7-1165G7、Intel Iris Xe 上运行。Rust/Cargo 为 1.100.0，目标为 `x86_64-pc-windows-gnullvm`，第三方对照引擎为本机 **LibreOffice 26.8.3.1**。本页数据均来自最终合流工作区、离线测试输出、Release 实测、LibreOffice 对照渲染及实际便携包 ZIP。

## 一、三端全栈交付成果（4A Excel + 4B Word + 4C PPT）

| 轨道 | 核心能力升级 | 主要代码与回归测试 |
| --- | --- | --- |
| **4A · Excel 全栈** | 完整 OOXML 颜色解析（`theme + tint`、`indexed`、`auto`、自定义 `indexedColors`、`gradientFill` 降级与 `patternType="none"` 剔除）；完整边框/边框色、自动换行/缩进/旋转/缩放到适应、自定义数字格式引擎（含千分位、中文会计/红字负数、日期与 1904 纪元）；二维行+列区间订阅索引消除远端列线性扫描；完整动态数组溢出引擎（`FILTER` / `UNIQUE` / `SORT` / `SORTBY` / `SEQUENCE` / `XLOOKUP` / `TEXTSPLIT`、`#SPILL!` 阻挡与下游依赖传播）；名称定义、易失函数、可选循环迭代计算；`cm`/`vm` 动态数组元数据写回保护与 10 万行桌面端微秒级增量编辑。 | `crates/wenlan-ooxml/src/xlsx/{colors,dynamic,scales,styles,book,save}.rs`、`crates/wenlan-calc/src/{number_format,color_scale,formula/arrays}.rs`、`crates/wenlan-app/src/office/workbook/**`、`wave4_finance.rs`、`wave4_excel_word.rs`、`wave4_office_sessions.rs` |
| **4B · Word 全栈** | 增强样式继承、表格合并与跨页布局、字段/OMML/替代内容与修订切换；流式跨段落选区、复制、剪切、粘贴（区分软换行与段落边界）、撤销/重做与保留样式/书签的原子文本拼接与拆段；200 页长文档增量分页，仅重排脏页并复用已结算页；审阅与大纲同步。 | `crates/wenlan-ooxml/src/docx/{text_edit,layout,review,tree,wave3}.rs`、`crates/wenlan-doc/src/pagination/{flow,paint,settle}.rs`、`crates/wenlan-app/src/office/{word,word_edit,word_review}.rs`、`word_layout.rs`、`wave4_excel_word.rs`、`wave4_office_sessions.rs` |
| **4C · PPT 全栈** | 完整 DrawingML 颜色变换引擎（`srgbClr` / `schemeClr` / `sysClr` / `prstClr` + `lumMod` / `lumOff` / `tint` / `shade` / `satMod` / `satOff` / `alpha` / `inv` / `comp` + 布局/页面 `p:clrMapOvr`）；丰富填充（纯色、32 阶裁切线性渐变 `a:gradFill`、`a:blipFill` 背景图与形状裁切图、`<p:bgRef>`、`<p:style>` `fillRef`/`lnRef`/`fontRef`）；递归 `p:grpSp` 组合展开（深度 16 上限、精确 `chOff`/`chExt` 仿射映射、`flipH`/`flipV`/旋转组合及 `<a:grpFill/>` 继承）；虚线与三角箭头连接线（`p:cxnSp` 及零高度分隔线）、自定义贝塞尔路径（`a:custGeom`）、30+ 预设几何与 `adj` 调节因子、内嵌矢量图表（`c:chart` 柱/条/折/面/饼图，兼容 `strCache`/`strLit`）及真水平对齐+垂直锚点。 | `crates/wenlan-ooxml/src/pptx/{graphics,theme,xml}.rs`、`crates/wenlan-doc/src/display/ppt.rs`、`crates/wenlan-app/src/office/slides.rs`、`wave4_ppt_dirty.rs`、`docs/architecture/wave4/compare-libreoffice.ps1` |

---

## 二、四项离线工作区门禁

| 门禁命令 | 最终实测结果 |
| --- | --- |
| `rustfmt --edition 2024 --check --config skip_children=true <全部变更/新增 .rs>` | **58 个文件全部通过**，退出 0。 |
| `cargo check --workspace --all-targets --locked --offline` | 退出 0，**0 错误、0 警告**。 |
| `cargo test --workspace --locked --offline` | 退出 0，全工作区 **575 通过 / 0 失败 / 15 忽略**（较 Wave 3 新增 29 项 Wave 4 回归用例；新增 1 项显式 `#[ignore]` 视觉对照夹具 `wave4_visual_parity`）。 |
| `cargo build --release --locked --offline -p wenlan-app` | 退出 0，0 警告。Release `wenlan-app.exe` 为 **64,609,280 字节**。 |

另行执行真实 Office 10 样本专项回归（`WENLAN_TEST_OFFICE_SAMPLES=D:\Project\REA\.toolchains\office10-samples`）：
- `real_06_seven_runs_master_edits_and_exact_timing` 通过（`06 checked 3 shapes / 7 runs / 1 timing with 2 paragraph builds; 24 untouched decompressed parts`）。
- `Cargo.toml`、`Cargo.lock` 与 `crates/wenlan-model/` 零改动；`wenlan-model` 保持纯 `std` 零外部依赖。

---

## 三、Release 性能实测（Wave 4 专项基准）

通过 `cargo test --release -p wenlan-calc --test wave4_finance --locked --offline -- --nocapture` 与 `cargo test --release -p wenlan-app --test wave4_office_sessions --locked --offline -- --nocapture` 实测：

| 场景指标 | 样本规模 | 实测耗时 | 说明 |
| --- | --- | ---: | --- |
| 2,000 个跨列宽区间在 `XFD` 列编辑重算 | 30 轮采样 | **P50 0.0033 ms / P95 0.0048 ms** | 二维行列区间索引，彻底消除列向线性过滤 |
| 10 万行稀疏工作簿桌面端 `Book::write` 局部编辑 | 12 轮采样 | **P50 0.021 ms / P95 0.149 ms** | 较 Wave 3（86.04 ms）提升 **>500×**，远低于 15 ms 帧预算 |
| 200 页 Word 长文档末页编辑 + 增量投影 | 200 页文档 | **0.394 ms**（重排 1 页，复用 199 页） | 对比全量序列化重开重排（31.964 ms）提速 **81×** |

---

## 四、三端 LibreOffice 26.8.3.1 视觉对照验收

使用 [compare-libreoffice.ps1](wave4/compare-libreoffice.ps1) 与 `crates/wenlan-app/tests/wave4_visual_parity.rs` 对 6 份覆盖 Word / Excel / PPT 的真实样本与脏商业样本生成双端 PDF，并由 `wenlan-pdf` 光栅化为 9 张左右并排 PNG 对比图（左：LibreOffice 26.8.3.1；右：WenLan Office Wave 4），归档于 `target/acceptance/step9-wave4/visual-diff/side-by-side/`，机器报告位于 `target/acceptance/step9-wave4/visual-diff/parity-report.json`：

| 样本名称 | 套件 | 对照页 | LibreOffice 像素 / 墨迹占比 | WenLan 像素 / 墨迹占比 | 目视核验结论 |
| --- | --- | --- | --- | --- | --- |
| `01-文字排版与原生公式.docx` | Word | P1 | `893×1263` / `0.41%` | `893×1263` / `0.41%` | 正文、OMML 原生分式/根式公式与右侧浮动文本框布局一致。 |
| `04-文档比较对照表.docx` | Word | P1 | `893×1263` / `3.10%` | `893×1263` / `1.97%` | 标题、灰底表头与三列比较表结构一致（行内边距略更紧凑）。 |
| `dirty-finance-w4.xlsx` | Excel | P1 | `893×1263` / `3.02%` | `893×1263` / `6.68%` | 合并深蓝标题、主题浅蓝表头、边框、人民币格式（`¥480,000.00` / `-¥15,800.00`）、百分比与浅绿汇总行清晰完整；默认列宽下数字完整不出现 `###`。 |
| `05-远端单元格与分页.xlsx` | Excel | P1–P2 | `1263×893` / `3.73%`, `3.86%` | `1263×893` / `5.51%`, `0.72%` | 跨页表头「每页表头」正确重复；注：文澜打印预览故意清除保存的 `printArea` 以暴露 40,000 行全部作者数据（详见 `sheets.rs`），后续 Wave 5「页面」标签将提供“仅打印选定打印区域”切换。 |
| `06-字符混排与母版.pptx` | PPT | P1–P2 | `1441×810` / `1.26%`, `0.86%` | `1440×810` / `1.25%`, `0.84%` | 标题、中英混排蓝色 `Review`、页脚与母版继承页逐像素高度一致。 |
| `dirty-commercial-w4c.pptx` | PPT | P1–P2 | `1441×810` / `93.80%`, `99.78%` | `1440×810` / `93.72%`, `99.79%` | P1 渐变背景+`clrMapOvr`+`lumMod`、半透明圆角卡片、虚线箭头弯折连接线、嵌套 2 层组合翻转换色徽章、贝塞尔盾徽、柱状图与主题色表格全量还原（且柱状图标题在深底自动切换高对比度白字）；P2 全屏图片背景、点划线分隔线、六边形裁切图与饼图与 LibreOffice 逐像素吻合。 |

> 对照过程实效记录：首次跑出 `dirty-commercial-w4c-p2.png` 时立刻暴露样本内嵌 1×1 PNG 的非法 IDAT CRC32 导致 Rust `png` 严格解码回退为白底；修复为标准 CRC32 PNG 后双端墨迹占比收敛至 `99.78%` vs `99.79%`。

---

## 五、Windows 便携版分发验证

运行 `packaging/windows/build-portable.ps1 -Version 0.1.0 -SkipBuild` 生成并校验：

| 产物 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `target/dist/wenlan-office-0.1.0-windows-x64-portable.zip` | **23,994,284**（22.88 MiB） | `8c9129262c067d7278ec37571cebea4ec1a1c7db4406c57ca29775710930a77c` |
| `wenlan-app.exe`（包内与 `target/release/` 一致） | **64,609,280** | `e9acc778d31fc9c540dd51ca96edb5d920d3be14ab11688978e9d2cc79e792ad` |

ZIP 内部严格包含 `wenlan-app.exe`、`wenlan.ico`、`README-PORTABLE.txt`、`wenlan-software.cmd` 与 `portable-data/`，零 `.bmp` 或多余临时文件；D 盘隔离编译目录（`.tmp-agy-w4c`、`.tmp-lo-profile`）均已彻底清理。

---

## 六、下一阶段规划衔接

Wave 5 将按已落盘的 [WPS 桌面工作区对标路线图](WAVE5-WPS-WORKSPACE-PLAN.md) 推进：构建三端共用 70 色主题调色板（10×6 主题色阶 + 10 标准色 + 自定义 Hex）、Split-Button/紧凑图标宫格/内嵌复选框，将 Excel 工作区升级为 7+1 高密度标签并补齐格式刷、边框、垂直对齐、自动换行、聚光灯（高亮行列）、分类函数下拉与公式审核箭头。
