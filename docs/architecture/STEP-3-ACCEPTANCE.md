# Step 3 本地验收

计算层只依赖 `wenlan-model`，生产存储层通过 model 的稳定轴段、公式绑定与区间引用接收计算结果。storage 的集成测试可直接调用 calc。两层在同一文件系统上的 SQLite 数据库中验证关闭、重开、撤销、压实与局部回收。

## 固定基线与复跑入口

对照砚页 v0.10.0 的 [test 目录](https://github.com/ZhaoZan010903/yanye-office/tree/18992374c93e112b5106a53002bc267c2ca5d338/test)。编号按该提交内各文件的 `test(...)` 顺序排列。五个文件共 20 个顶层用例，源文件有 110 个静态 `assert.*` 调用点。数组断言、循环和异常断言各按一个源码位置计数。下表按场景对应 Rust 测试，允许一个 Rust 测试覆盖多个原断言。

| 来源与序号 | 校验数据或操作 | Rust 测试入口 |
| --- | --- | --- |
| spreadsheet 1 | 七个条件计算结果，含转义引号、中文通配、字符串拼接、短路自引用 | `formula_engine::baseline_conditional_aggregation_and_lazy_branches` |
| spreadsheet 2 | B1/B2 复制到 D4/D5 时相对重绑，绝对地址、字体加粗、填充、数字格式 | `sheet_commands::rectangular_paste_moves_relative_refs_and_explicit_styles_then_fill_keeps_formats` |
| spreadsheet 3 | 非空或重复合并拒绝、覆盖区禁写、解合并、B2:D4 插行变 B3:D5、宋体 18、24.5 字宽、44 磅行高、H8 填充百分比与冻结表头 | `sheet_commands::merged_title_style_authored_width_and_height_follow_stable_ids`、`spreadsheet_reports::list_replacement_merge_comments_conditional_rules_and_signed_chart_use_native_workbook` |
| spreadsheet 4 | 跨表转义单引号、10→13、22.6、15 位整数、循环修复、除零和未知函数、重命名 | `formula_engine::baseline_quoted_sheets_numeric_precision_cycles_and_repair` |
| spreadsheet 5 | 不连续显示行的外框/全框/清除、双下划线、删除线、顶对齐，12,345.68 与 3.41E-03 | `sheet_commands::borders_apply_only_to_displayed_rows_and_format_numbers` |
| spreadsheet 6 | 删除行后点引用失效、范围收缩、插列绝对端点、跨表结果 3 与 7，AA100 和 HX200 | `formula_engine::structural_baseline_multiple_undo_redo_and_sheet_removal`、`sheet_commands::csv_tsv_escaped_text_trailing_fields_and_formula_results` |
| spreadsheet 7 | CSV、TSV、BOM、引号、逗号、嵌入 CRLF、尾空格项、未闭合引号，公式导出为 24 | `sheet_commands::csv_tsv_escaped_text_trailing_fields_and_formula_results` |
| spreadsheet 8 | 向右/向下填充、混合绝对标记、百分比两种显示、删除被引用表 | `sheet_commands::rectangular_paste_moves_relative_refs_and_explicit_styles_then_fill_keeps_formats`、`formula_engine::structural_baseline_multiple_undo_redo_and_sheet_removal` |
| spreadsheet 9 | 原生模型保留工作表 ID 和前导零文本，跨表重开结果 17；文件导入重名、PK 及坏包拒绝归 4A | `sheet_commands::leading_zero_text_and_referenced_sum_survive_native_workspace_roundtrip` |
| sheet-rules 1 | VLOOKUP、SUMIFS、COUNTIFS、IFERROR 的 12 项结果和错误码 | `formula_engine::baseline_lookup_multicriteria_and_all_error_contracts` |
| sheet-rules 2 | A2:A1048576 规则被 A4:A6 分割，无效批量写入原子拒绝；插行后端点和末行覆盖 | `sheet_commands::full_column_validation_moves_while_implicit_blank_tail_is_evicted_and_undo_restores_entries` |
| sheet-rules 3 | 精确筛选、列表、条件色、两组图表值 [90,50] / [-35,16] 与空白，配置往返 | `spreadsheet_reports::list_replacement_merge_comments_conditional_rules_and_signed_chart_use_native_workbook`、`typed_configuration_roundtrip_preserves_stable_sources_and_rejects_wrong_kind` |
| pivot-axes 1 | 多层平均与缩进、零值 / 空白选择、条目消失后的选择回退，50 / 20 / 32 | `spreadsheet_reports::compact_average_zero_blank_and_removed_members_match_pivot_axes` |
| sheet-pivot-refresh 1 | 倒序报告依赖、局部刷新、上游 30→35、循环拒绝及旧结果保留 | `spreadsheet_reports::report_dependencies_reversed_source_order_refresh_cancel_cycles_and_collision_are_atomic` |
| database 1 | 三视图稳定 ID、日期、关联标题、-6.75、13 位有效数字与计算错误显示 | `base_views::typed_cells_relations_formulas_share_views_and_refresh_together` |
| database 2 | 负值、小数正反数值排序；空值始终末位 | `base_views::signed_decimals_sort_numerically_and_missing_values_last` |
| database 3 | 删除标题与被公式引用的字段受保护，清理列值、分组键与已删记录的关联 | `base_views::field_and_record_removal_protect_formula_operands_and_clear_links` |
| database 4 | 原生 JSON 类型、CSV 转义显示矩阵与旧 5,000 行 / 64 字段 / 32,767 UTF-16 单元导入配置 | `base_views::json_and_csv_interchange_preserve_types_or_display_and_validate_limits` |
| database 5 | 非法日期、数字、复选、选项、悬挂关联、写入公式结果拒绝整次编辑或导入 | `base_views::corrupt_typed_imports_and_edits_fail_atomically` |
| database 6 | 日历选择、字段类型、记录 ID、已改值、标签和公式重开后保持一致 | `base_views::workspace_view_and_typed_values_survive_close_and_reopen`、storage 的 `base_views_restart` |

20 个场景中，15 个完全属于本步；另外 5 个同时含文件断言（spreadsheet 3、5、9，sheet-rules 3，pivot-axes 1）。本步取证涵盖这些用例的内核数据与结果。ZIP 部件、XLSX 格式映射、导入工作表重名、本机 Excel/WPS 文件互开分别在 Step 4A、8B 取证。透视递进 62→76→78→140 另来自固定提交的 `pivot-roundtrip.ps1`、`pivot-workspace.mjs`，对应 `spreadsheet_reports::excel_wps_pivot_roundtrip_milestones_and_typed_slicers_use_live_formula_results`。

## 轴、重算与交换边界

Step 4A / 8B 互验备忘：数值型 COUNTIF / COUNTIFS 将 Blank 按 0 比较，沿用砚页 v0.10.0 的行为。以真实空单元格、数值零、空字符串和数值条件构建同一工作簿，在 Excel / WPS 重算后记录各自结果，再决定是否调整。

- 行列顺序使用带累计长度和像素的 AVL 树与稳定 ID 逆索引；默认行、列各一段。隐藏行列保留逻辑地址。轴几何以 96 DPI 逻辑像素度量，编辑器另存字体字宽单位和磅值。SQLite 对结构变更记录有序切片，只改受影响的段。
- 活动依赖决定增量失效，持久引用来自完整的绑定表达式。未执行分支可以在未来激活，仍保留其持久引用。对已经删除的行列，回收同时要求检查点、撤销水位和精确引用检查通过。无法解读的旧版对象继续保护其潜在引用。
- 记录、选项、关系、日期和复选框在版本化 JSON 中保留原类型。显示矩阵按字段顺序展开，关联取所指记录的现行标题，多选以标签名展开。带类型矩阵保留数值、日期、布尔和空值。导入显示矩阵生成新的文本字段和稳定 ID。文本排序使用 Unicode 与自然数字顺序。
- 分页在逻辑页带上定位指定页码，保留重复标题及合并区的局部可见矩形。界面实际呈现、打印驱动、GPU/IME 和文件格式实物互验在后续各自的验收点测量。

整表排序重排稳定行身份；矩形排序重绑所选区内的相对公式并搬移局部样式；筛选只生成可见行区间。普通排序压缩空键行，仅在调用方明确请求逐行排列时展开。图表的绘图锚点和数据源分别保存，透视数值可按行层级、列成员、切片器下钻到带稳定行列 ID 的源记录。

SQLite 规划一次结构提交会读取该轴当前的全部段，实际写入只涉及变化段。旧库含无法解析的绑定时，回收器保守保留潜在引用，直到重新绑定，或对应的撤销历史退出保留水位。公式覆盖本步列出的 15 个函数，嵌套语法深度上限为 128；跨单元格依赖使用独立的迭代调度，回归包含 4,096 级依赖链。

## Windows 本地验收记录

2026-11-27，Windows 11 专业版 10.0.26300，Intel Core i7-1165G7（4 核 8 线程），系统可见内存约 15.8 GiB，Rust/Cargo 1.100.0，`x86_64-pc-windows-gnullvm`。以下耗时使用 release 构建和单测试线程，统计本地引擎调用；三视图计时包含生成记录 ID 和分组，不含 GUI、文件打开或设备呈现。

| 命令 | 结果 |
| --- | --- |
| `cargo fmt --all --check` | 退出 0，无输出。 |
| `cargo check --workspace --all-targets --locked --offline` | 退出 0，零警告，Cargo 报告 14.85 s（含等待构建目录锁）。 |
| `cargo test --workspace --locked --offline` | 退出 0，各测试程序合计 142 通过、0 失败、1 默认忽略；calc 55，model 34（含编译失败文档测试），storage 53。 |
| `cargo test --release --locked --offline -p wenlan-calc -- --nocapture --test-threads=1` | 退出 0，55 项通过，0 失败。 |
| `cargo test --locked --offline -p wenlan-storage --lib installed_libreoffice_roundtrips_all_seven_legacy_formats -- --ignored --nocapture` | LibreOffice 26.8.3.1，本机 soffice.com 和相邻 office10-samples。1 通过、0 失败、25 过滤，273.02 s。DOC/RTF/ODT、XLS/ODS、PPT/ODP 全部完成与各自现代格式的往返。 |
| `cargo tree --locked --offline -p wenlan-calc --edges normal` | 唯一子节点为 `wenlan-model v0.1.0`，该节点没有依赖。 |

| 30 次采样 | P50 | P95 | 最大 |
| --- | ---: | ---: | ---: |
| 20,000 个非空格，含 2,000 个公式；一次编辑后 2,000 个公式全部重算 | 7.4394 ms | 10.3739 ms | 11.1298 ms |
| 20,000 个常量另加 2,001 个公式；一次编辑后仅计算 2 个 | 1.4068 ms | 2.0197 ms | 2.2763 ms |
| Base 10,000 条 × 12 字段，表格 | 0.231 ms | 0.378 ms | 0.563 ms |
| 同一批记录，看板 | 0.753 ms | 1.415 ms | 1.710 ms |
| 同一批记录，日历 | 1.120 ms | 1.836 ms | 2.097 ms |
| 8 个非空格，整张表范围求和、百万行双列透视及图表缓存一起构建 | 0.032 ms | 0.051 ms | 0.312 ms |

两组公式基准均预热 5 次。第一组冷算 6.0045 ms，改变无关格时求值 0 次，耗时 10.3 µs；第二组冷算 8.8604 ms，无关格求值 0 次，7.9 µs。独立的朴素求值器对 96 个公式执行 300 轮逐格比对，共 28,800 个值。随机轴测试覆盖 900 次混合编辑；8,192 个碎片逆排后逐个核对 ID、像素和树高。

对 `A1:XFD1048576` 的一个范围订阅在区间索引中占一条逻辑订阅、一个行区间，逐格点边数为 0。1,048,576 行内仅 5 个有键行的排序生成 11 个连续区间，两份置换缓冲总容量为 216 字节。以 Windows Job Object 在进程启动前挂接，并读取退出后的 `PeakProcessMemoryUsed`；各场景单独启动 release 测试进程三次，最大已提交内存分别为稀疏整表样本 1.31 MiB、2 万非空格带 2,000 公式样本 38.71 MiB、三视图样本 11.98 MiB。该数值含测试程序自身分配，与工作集及 GUI 整机预算采用不同口径。
