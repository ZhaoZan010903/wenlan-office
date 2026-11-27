# Step 5C 本地验收 · 文本、写作、分页与 PDF 输出

测试日期为 2026-11-27。上游基点是 WenLan Team 的 Step 5B 提交 `3b3dcd4712e227a1b73394dc063cdf3f2015859e`。本步的运行入口在 `crates/wenlan-doc`，界面通过源码补丁、编辑会话、分页结果和显示列表调用内核。

## 运行时边界

| 用途 | Cargo.lock 锁定版本与契约 |
| --- | --- |
| 工作区 | 正向依赖 `wenlan-model`、`wenlan-canvas`。测试用 `wenlan-ooxml` 读实物，`wenlan-calc` 生成实际打印区域，`wenlan-pdf` 回读输出。model 的 normal tree 只有自身。 |
| 排版与字形 | Parley 0.7.0、Fontique 0.7.0、Skrifa 0.37.0。字库保留字体字节内容指纹、face index，输出消费原字体字节、原始字形 ID、坐标和 UTF-8 簇。 |
| 源码与编码 | pulldown-cmark 0.13.6、syntect 5.3.0、two-face 0.5.2+bat-0.26.1、encoding_rs 0.8.35、chardetng 0.1.17、quick-xml 0.42.0。语法状态机使用 fancy-regex，依赖树中 Oniguruma、GUI、SQLite 的 normal 依赖数均为 0。 |
| PDF | Krilla 0.8.2 只在 `output` 内部使用。lopdf 0.47.0 读取逐页子集包并重编间接引用，tempfile 3.27.0 管理输出暂存与磁盘 xref，SHA-256 使用 sha2 0.10.9。 |
| 重复依赖审计 | 全工作区 `cargo tree -d --locked --offline` 显示 skrifa 0.37.0 / 0.42.1 / 0.44.0 / 0.49.0，read-fonts 0.35.0 / 0.39.2 / 0.41.0 / 0.46.0，kurbo 0.10.4 / 0.12.0 / 0.13.1，peniko 0.5.0 / 0.6.1，vello_cpu 0.0.5 / 0.3.0。Krilla、Hayro 的私有代际通过上述字节与几何接口隔离。 |

## 固定基线逐项对照

参考版本为砚页 `18992374c93e112b5106a53002bc267c2ca5d338`。三个文件共有 **13 个本步适用场景**，TXT 9 个，Markdown 4 个。原 `readers` 的 PDF 原件绑定场景归 Step 5A / 文件中心。[readers](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/test/readers.test.mjs) · [txt-history](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/test/txt-history.test.mjs) · [writing-tools](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/test/writing-tools.test.mjs)

| 来源 | 行为与本地 Rust 证据 |
| --- | --- |
| readers 1 | BOM、连续空行、混合行尾及缺失末换行。`txt_editor::readers_bom_mixed_ending_blank_and_missing_final_separator`。 |
| readers 2 | 只读预览、识别歧义、确认旧编码、保留原件字节。`readers_legacy_preview_is_explicit_then_lossless` 及长 ASCII 前缀回归。 |
| txt-history 1 | UTF-16LE 小众行尾与分组删除、一次撤销恢复原字节。`history_mixed_minorities_and_grouped_delete`。 |
| txt-history 2 | 多范围编辑、代理项边界、UTF-8 计量、逐 UTF-16 单位恢复。`history_multi_range_surrogates_replay_exact_units_utf8_quota`。旧 JS 的 JSON 工作区配额在 Rust 中对应文本投影字节数及独立存储层契约。 |
| writing-tools 1 | 大磁盘 Markdown 的源码阈值按 262,144 UTF-8 字节计。`markdown::writing_tools_disk_utf8_threshold`。 |
| writing-tools 2 | 搜索跨字符标记、在对象和段落处分隔。`writing_tools_literal_search_across_marks_stops_at_objects`。 |
| writing-tools 3 | Unicode 编辑后未触及的 CRLF / LF / CR 各自保留。`writing_tools_unicode_patch_mixed_eol`。 |
| writing-tools 4 | 绕过代码、转义与金额分隔符，保留源行范围，识别两类围栏。`writing_tools_figures_and_delimiters`。 |
| writing-tools 5 | 编码、BOM、行尾整批变更与可逐字节撤销。`writing_tools_conversion_undoes_and_redoes_format_and_exact_source`。 |
| writing-tools 6 | 复制、移动、排序、去重、去尾空白、大小写与尾换行，选区末尾在下一行行首时排除该行。`writing_tools_line_commands_and_trailing_line`。 |
| writing-tools 7 | 行书签随插入移动，首末循环。`writing_tools_bookmarks_follow_insertions_and_cycle`。 |
| writing-tools 8 | GB18030 黄金字节 `d6d0cec40d0a9439fc360a95328236`、四字节跨片、U+E5E5 拒绝单元。`writing_tools_gb18030_canonical_four_byte_and_rejection`。 |
| writing-tools 9 | GBK 的 `d6d0a2e3` 保留、替换别名与不可编码的 😀 诊断。`writing_tools_gbk_alias_keeps_source_bytes_and_rejects_loss`。 |

### 大文本与交互投影

- TXT 的不可变原件快照与增量缓冲通过 32 KiB 量级的叶片组成持久化 AVL 树。随机 1,200 轮编辑逐次对照扁平 UTF-16 文本，检查行数、UTF-8 字节数及树高平衡。额外覆盖物理片边界穿过 CRLF、代理对、GB18030 四字节序列，密集替换、取消、真实文件流式保存。排序与去重会暂存所选行。
- 固定提交的 Markdown 夹具原始 blob 为 **672 B / LF**。测试按原互验步骤恢复为 **704 B / 32 个 CRLF**，依次写入“ · 初校”“ · 定稿”“砚页复核。”后达到 **739 B / 32 个 CRLF**。核对大小写引用、脚注两处使用和两个独立返回入口、两种图形、改写引用地址和撤销。[原夹具](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/test/fixtures/markdown-interop.md)
- `markdown`、`markdown_edits`、`markdown_layout`、`markdown_objects`、`markdown_registry` 对照源码范围、行尾、标记显隐、视图切换、选择与滚动锚点、表格/列表/待办事务、围栏闭合、缩进/退格、成对补全、纯代码复制、折叠和软换行逻辑行号。授权目录内图片、带目标的链接、着色文本、数学盒、Mermaid / flow / sequence 投影均有覆盖。损坏或超出支持范围的图形保留源码和诊断。
- 192 种离线登记分为 **79 项专用语法、15 项同族语法、97 项通用词法、1 项纯文本**。调用方可查询实际覆盖档位。Rust、TypeScript、PowerShell、Dockerfile 等有独立样例。缓存记录每行的解析状态和作用域栈，改动传播至相邻行状态收敛；测试核对其他代码块重算为零。
- Markdown 打开时建立全文行、块和引用索引，可视窗单独触发字形排版。普通围栏内按键走局部更新，包含围栏开闭或引用定义变更的结构编辑可重新索引全文。16 ms 指标对应上面的单键负载。
- Typora 1.14.15 的本地 REA 静态资料用于核对交互，主要依据 `typora-rea-analysis/README.md`、`rea-editor-pages-summary.json` 与发行包文档 `Table Editing.md`、`Code Fences Language Support.md`。重点对照表头后回车、按语言选择代码围栏、行内编辑与静态预览的关系。Rust 实现及测试在本仓库独立运行。

### 排版、分页与两条输出路径

- `shaping_math` 和 `math_variants` 验证中西文、BiDi、组合字符、emoji、UTF-8/UTF-16 光标、缺字记录、全段混合样式、中文行首行尾禁则及制表位。最终显示列表使用 pt，Parley 坐标使用 96 DPI DIP。Word 内部以有符号 EMU 保存几何。数学树保留原 XML / LaTeX，支持分式、带次数根号、上下标、巨算符上下限、伸缩定界符、矩阵与分段式。支持的 OpenType MATH 字体提供度量以及括号和根号的纵向变体；超出变体范围使用缩放。
- `word_layout` 覆盖连续/下一页/奇偶页节、不等宽栏、横纵混排、首/偶/默认页眉页脚与继承、行号重编、换段与行网格、浮框、修订视图、孤行控制、跨页表头与行内续排、脚注续排与尾注。PAGE / NUMPAGES / REF / TOC 回填与尾页编辑检查物理页边界复用、修订源锚点、震荡保护和跨文稿缓存隔离。
- 外部 `01-文字排版与原生公式.docx` 以只读方式经 Step 4B 解包。测试使用其四个正文段落和一个原生公式，确认 A4、四边 72 pt、浮框所在段落及其 (210, 12) pt 偏移、160 × 48 pt 尺寸，容差 1 pt。偏移的参照分别为所在栏与所在段落。矩形两侧/上下/叠放环绕已测；任意封闭轮廓的 tight / through 环绕与原应用像素级分页属于后续互验边界。
- `display_model`、`display_sources` 验证电子文档块、TXT 窗口、PPT 实际页幅和母版、表格打印真实分页区域及重复标题。布局携带稳定 ID 与文本/单元格/幻灯片对象锚点，所有输出共享 `wenlan_model::drawing::DisplayList`。
- 普通输出由 Krilla 嵌入原字形子集、Unicode 簇、矢量路径、链接和目录。内存估算超过阈值时改为逐页生成和写出可达对象，磁盘暂存交叉引用偏移，最终顺序组装。默认分流预算 64 MiB，单页估算预算 128 MiB。单页仍须能在预算中生成，跨页可重复嵌入字体子集。经典 xref 字节偏移最大 9,999,999,999。指定页范围时重映射目录，取消、过期修订、超预算均不发布半成品。
- 同一份两页混排夹具包含中文正文、真实折行行号、脚注、浮框、OMath 分数、着色代码、Mermaid 向量图和横向次页。两种 PDF 经 `wenlan-pdf` 回读，逐字文本、换行及字形四边形对齐；另断言脚注与浮框的实际归页及位置。Poppler `pdfinfo` 辨识两页，`pdftoppm` 独立光栅化后检查了首页与横向末页。pypdf 6.21.4 严格模式验证两份摘取文本完全相同、各有一个书签与一条首页链接，页幅依次为 595.3 × 841.9 pt 和 841.9 × 595.3 pt。本机可用的 Poppler 命令中没有 `pdftotext`。

## Release 性能

以下均为本机 Windows 优化构建。`txt_bench` 中跳行包含读取目标行，写回落到实际文件；10 MiB 为 15 轮，100 MiB 为 7 轮，该轮数下最近秩 P95 等于样本最大值。

| 场景 | P50 | P95 | 其他核验 |
| --- | ---: | ---: | --- |
| 10 MiB TXT 打开并取 55 行 | 46.672 ms | 53.160 ms | 321 片，进程峰值工作集 5,525,504 B |
| 10 MiB TXT 跳行并读 / 中部插入 | 0.312 / 0.318 ms | 0.488 / 0.383 ms | 跳行预算 200 ms |
| 100 MiB TXT 打开并取 55 行 | 689.793 ms | 1044.276 ms | 3,201 片，进程峰值工作集 5,677,056 B |
| 100 MiB TXT 跳行并读 / 中部插入 | 0.382 / 0.434 ms | 0.888 / 1.077 ms | 文件快照与分段索引 |
| 100 MiB TXT 扫描至 1/3 后取消 / 流式写回 | 245.399 / 136.215 ms | 289.314 / 151.758 ms | 取消计时含此前扫描，写回计时含真实文件输出 |
| 1 MiB Markdown 单键编辑 | 1.867 ms | **2.595 ms** | 30 轮，最大 2.848 ms，门槛 16 ms |
| 30 页 Word 稿冷首屏 | **26.006 ms** | — | 5 次最大 32.835 ms，含新分页器与字体发现 |

Markdown 输入为 1,048,576 字节、10,000 行、50 个代码块。首屏投影实际 15 个可见块，耗时 **172.775 ms**（限值 1,000 ms）。单键计时包含源码事务、增量高亮与脏块 Parley 重排。含预热的 31 次编辑共重算 31 行，不相关代码块为零。Word 200 页完整收敛 **323.766 ms**，两轮合计排 400 页、末页字段为 200/200。末页改字耗时 **3.735 ms**，复用 199 页、仅重排 1 页。Word 基准以显式页界控制输入页数，每页含一个标题与 13 个中英文段落。

```powershell
cargo run --release --locked --offline -p wenlan-doc --example txt_bench -- 10
cargo run --release --locked --offline -p wenlan-doc --example txt_bench -- 100
cargo run --release --locked --offline -p wenlan-doc --example markdown_bench
cargo run --release --locked --offline -p wenlan-doc --example word_bench
cargo test -p wenlan-doc --locked --offline --test word_layout -- --include-ignored
```

最终版在空目录冷编及工作区构建同时运行时，重复执行 Word 基准得到首屏中位 48.559 ms（最大 106.832 ms），200 页完整收敛 697.817 ms、末页改动 5.182 ms。两轮的分页次数、页码和复用数一致。

## 最终门禁与磁盘

| 在仓库根执行的命令 | 实测输出 |
| --- | --- |
| `cargo fmt --all --check` | 退出 0，无格式差异，1.70 s。 |
| `cargo check --workspace --all-targets --locked --offline` | 退出 0，0 条警告。Cargo 显示 2m 54s，命令耗时 175.25 s。 |
| `cargo test --workspace --locked --offline` | 退出 0，汇总 **376 passed / 0 failed / 11 ignored**，0 条警告，327.85 s。 |
| 全新 `CARGO_TARGET_DIR=target/step5c-final-cold` 下运行 `cargo test -p wenlan-doc --locked --offline` | 退出 0，**67 passed / 0 failed / 1 ignored**，0 条警告，376.30 s。 |
| `cargo test -p wenlan-doc --locked --offline --test word_layout -- --include-ignored` | **15 passed / 0 failed / 0 ignored**，实际样件 `physical_a4_72pt_anchor_offsets_and_extents` 已执行，测试运行 1.60 s。 |
| `cargo clean --target-dir target/step5c-final-cold` | 退出 0，Cargo 报告 `Removed 4529 files, 2.1GiB total`。清理前实测文件总长 **2,295,699,427 B**，清理后该目录不存在。 |

最终 45 个 Rust 源码/测试/基准文件中，`unsafe`、`todo!()`、`unimplemented!()` 命中数均为 0。源码继承 workspace 的 `unsafe_code = "forbid"`。门禁日志位于被 Git 忽略的 `target/acceptance/step5c/`，包括 `final-workspace.txt`、`final-cold-result.txt`、`final-word-sample.log`、`markdown-bench-final.log`、`final-word-bench.log`、`txt-10.log`、`txt-100.log` 及 `pypdf.log`。

冷编与 PDF 回读暂存清理后，按普通文件长度计，`target/` 合计 **17,658,862,233 B（16.446097 GiB）**，其中 debug **15.491 GiB**、release **0.955 GiB**。全目录 **0 个 BMP**。本步视觉证据为 `pdf-proof/page1.png` 与 `pdf-proof/page2.png`，分别为 17,592 B 和 3,906 B。两份测试 PDF 在独立回读和取样完成后已清理。
