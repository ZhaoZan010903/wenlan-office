# 文澜本地数据与文件写回设计

本文是 Step 0 的设计附件。文稿在工作区内独立存在，磁盘文件通过绑定与文稿关联。关闭一个标签、移动磁盘路径或移除一个查找索引，都不会改动文稿和内部对象的标识。八个 crate 中，`wenlan-model` 定义标识、引用及一致性规则，`wenlan-storage` 拥有数据库、文件句柄和写回队列，格式与渲染模块只消费特定修订的内容。

## 1. 标识与 SQLite 逻辑表

普通实体使用纯标准库的 128 位强类型标识，如 `DocumentId`、`BlockId`、`FieldId`、`RecordId`、`NodeId`、`EdgeId`。外层在离线创建时分配 UUIDv7，数据库以 16 字节 BLOB 存储，唯一约束负责检出碰撞。主键与可见位置分离。复制出一个独立文稿时，分配新实体标识并一次性重映射内部引用。移动、撤销删除以及切换视图沿用原标识。导入旧资料时保留可复用的既有标识，旧字符串别名保存在迁移映射中。

下表给出逻辑主键、载荷和查询入口。复合所属关系建立相应的复合唯一键和外键。跨表引用由同一工作簿或数据库文稿校验，跨文稿导航链接显式记录目标文稿。所有外键连接启用 `foreign_keys=ON`。

| 表与主键 | 主要字段、约束和访问方式 |
| --- | --- |
| `workspaces(ws_id)`、`documents(doc_id)` | 工作区保存 `head_rev, active_doc_id`。文稿保存 `ws_id, kind, parent_id, order_key, title, favorite, created_at, updated_at, deleted_at, doc_rev, model_version`。父文稿必须同工作区，事务中检验无环。按 `(ws_id,parent_id,order_key,doc_id)` 分页。软删除隐藏后代。按旧规则恢复文稿并复用 ID。 |
| `tree_state(ws_id,doc_id)`、`doc_links(source_doc,source_anchor,link_id)` | 保存折叠状态和有类型的目标锚点。恢复时验证活动页及祖先可见。反向索引按目标文稿与实体定位，支持子页、目录、交叉引用和本地全文搜索跳转。 |
| `entities(entity_id)`、`blocks(block_id)` | 实体登记所属文稿和类型，子表主键引用登记表。同文稿引用以 `(doc_id,entity_id)` 校验，块父节点指向 `blocks`。块含 `doc_id,parent_block_id,order_key,kind,attrs,content_rev`。顺序键只用于排列，可局部重排。 |
| `text_chunks(chunk_id)`、`text_pieces(block_id,piece_key)` | 不可变文本片段保存内容或附件引用、编码长度、换行计数。片表保存 `chunk_id,start_byte,byte_len` 与顺序，累计字节、标量及行数索引用于定位。大字段通过分块读取。原始 TXT 片保存原编码字节，新增片保存可编辑文本，另存编码、BOM、混合行尾映射和末行状态。 |
| `anchors(anchor_id)`、`doc_items(item_id)` | 锚点含 `doc_id,block_id,text_position,affinity`。工作修订内按边界与偏向解释，文本编辑同步变换位置，拆/并段同步重映射。批注、修订、书签和域范围可跨块，保存起止锚和状态。节、页眉页脚、脚注尾注、公式等保持结构与关系，磁盘文件中的局部编号单独映射。删掉锚点覆盖内容时按对象语义缩短、折叠或标为失效。 |
| `sheets(sheet_id)`、`axis_runs(run_id)`、`axis_segments(sheet_id,axis,order_key)` | 表保存所属文稿、顺序及名称。run 保存所属表、轴类型和创建长度。segment 保存 `run_id,first_offset,count,visible,geometry_ref`。检查方向、所属表与区间边界，当前排列内活跃切片互不重叠。索引 `(run_id,first_offset)` 服务逆向定位。 |
| `cells(sheet_id,row_run,row_off,col_run,col_off)` | 复合主键采用 `WITHOUT ROWID`。保存有内容单元格的类型和值、公式引用以及局部属性。按行 run/offset 范围取数，加列优先二级索引服务列向访问。行列键均须属于本表和正确方向。删除轴段时保留撤销所需 tombstone，显示层和求值器排除删除项。 |
| `sheet_ranges(range_id)`、`sheet_objects(object_id)`、`formula_defs(formula_id)` | 样式、合并、条件格式、数据验证、筛选和打印等区域规则存稳定端点及扩展策略。图表、透视、切片器以对象 ID 引用源与字段。持久化公式原文、已绑定引用、相对/绝对标记和语法版本。DAG、范围索引及结果缓存可依修订重建。 |
| `base_fields(field_id)`、`base_records(record_id)`、`record_values(record_id,field_id)`、`record_links(record_id,field_id,target_id)`、`base_views(view_id)` | 字段保存类型、选项稳定 ID 与计算定义。记录保存所属文稿和顺序。值与两端记录须属同表。同表关联的多值独立存边。表格、看板、日历只保留视图定义、分组、日期和筛选配置，共用记录与字段。人员字段保留本地数据。 |
| `slides(slide_id)`、`slide_masters(master_id)`、`slide_objects(object_id)`、`slide_effects(effect_id)` | 幻灯片引用母版并保存顺序和备注。对象记录字符片段、几何、图层。动画目标按对象 ID 绑定，保存顺序、路径和触发关系。重排不影响对象标识。 |
| `canvas_nodes(node_id)`、`canvas_edges(edge_id)`、`canvas_strokes(stroke_id)` | 节点保存所属画布、几何、类型、泳道、分组和锁定。边以同画布节点 ID 与端口键确定端点，附标签及人工拐点。画布空间索引和自动寻路缓存由节点/边当前修订派生。 |
| `pdf_pages(page_id)`、`pdf_annotations(annotation_id)` | 页面关联原件摘要、原页索引和当前顺序。抽取、合并时映射源页身份。批注关联页 ID、原始页空间中的四边形或点以及内容。裁切、旋转和缩放通过变换换算，几何坐标不依赖显示 DPI。 |
| `files(file_id)`、`bindings(binding_id)`、`file_backups(file_id)` | 文件记录路径、身份信息、最近访问和观察到的摘要。绑定保存 `doc_id,file_id,extension,base_sha256,saved_doc_rev,dirty,close_acknowledged,format_options`。源 SHA 和工作区修订单独校验。已知路径更名时保留文件 ID。文件缺失仍能恢复草稿。备份登记其摘要与路径。 |
| `blobs(sha256)`、`blob_refs(owner_id,role,sha256)`、`package_bases(doc_id,base_rev)` | 不可变附件、原包、未识别部件可按哈希去重。引用来自模型、原包、未完成写回及可恢复历史。记录长度、类型和存储位置。发布前校验摘要。导入的工作簿基线另带旧 `file_id,source_sha256`。 |
| `operations(op_id)`、`checkpoints(doc_id,doc_rev)`、`write_intents(intent_id)` | 操作含 `ws_id,base_rev,commit_rev,payload_version,payload_ref,payload_sha256`，唯一 `(ws_id,commit_rev)`。检查点固定不可变片及引用，写回意图含目标、原摘要、新摘要、本次输出的文稿修订、临时文件和阶段。 |
| `search_units(rowid INTEGER PRIMARY KEY)`、`search_fts`、`index_queue(doc_id,entity_id)` | 稳定实体 ID 和文稿修订映射到 FTS5 整型 rowid。保存搜索投影、原文锚点和规范化映射。队列登记需要更新的最新修订。 |
| `migration_runs(import_id)`、`legacy_id_map(import_id,kind,scope,legacy_key)` | 保存源快照摘要、适配器版本、进度和复核结果。映射以旧对象所属范围区分同名键，并保留旧行列坐标、历史 ID 和新 ID，重试可复用。 |

## 2. 行列身份与百万级网格

一个新工作表只创建一个默认行 run 和一个默认列 run。行身份为 `RowId = (AxisRunId, immutable_offset)`，列同理，用两个不同的领域类型防止混用。以零基计数，末格的初始键是默认行 run 的 `1048575` 与默认列 run 的 `16383`。复合标识无需压进 16 字节。每个 run 的长度与标识一经分配便固定，一个空工作表也就无须写入百万条轴记录。

例如在第 2 行前插入一行，旧第 2 行的 `(R,1)` 随原记录移到 A3 所在行。将旧 run 切成 `[0,1)`、`[1,n)` 两段，新行获得新 run。两段继续引用 R。若工作表已达格式逻辑上界，末尾等量空白占位退出可见域。被挤出的末行含值、显式局部样式、合并或其他有效对象时按电子表格语义拒绝本次插入并保留原状态。删除已有行后，相应旧 ID 的引用产生 `#REF!`，末尾补入可寻址空行使用新身份。排序区分筛选后的显示次序、移动区域内容和结构性插删，按操作种类更新引用。表格地址按当下序列 rank 生成，界面不持久化旧 A1 文本作为定位主键。

删除轴段的 tombstone 随撤销历史压实回收。仅当已越过撤销/重做与恢复检查点的保留边界、所有持久引用都已释放或转成稳定失效标记时才能回收，历史 ID 不复用。插行挤出末行或插列挤出末列时，整列/整行继承的默认空白样式不构成有效对象；实际值、显式局部样式、合并、批注和锚定对象仍须检查。

内存按轴维护带子树逻辑数量、可见数量与尺寸和的有序树。行号、滚动偏移与身份的互查只访问相关树枝。区间端点、全列公式和条件格式使用区间索引。单元格以 run/offset 和稀疏的已用记录为准，行高、列宽、隐藏、整列样式写入区间。视口转换为一组行列 run 切片，再读取相交记录。常用位置瓦片可以缓存，键包含工作表、序列修订与瓦片位置。后台按修订生成缓存，发布前检验，账簿保存与恢复都以实体和区间记录为准。

## 3. 本地事务、分块与中文检索

本地文件系统上的 SQLite 开 WAL、`synchronous=FULL`，单写者串行处理可重试操作。短事务中先按操作 ID 查重，同 ID 同摘要返回原确认。同 ID 不同摘要或基础修订已落后时保留冲突草稿。再用 `BEGIN IMMEDIATE` 内的一致视图复核条件，写正文增量、修订、操作回执、索引待办和不可变附件引用。只有 commit 成功才更新界面持久化状态。读取者使用短快照，空闲时执行有界 checkpoint。重放经验证的检查点和后续操作，避免对同一操作应用两次。跨多个文稿的单次操作共享同一工作区事务。正常编辑只提交变化的片、属性或轴段。[SQLite WAL](https://sqlite.org/wal.html)

二进制输入采用可定位句柄、缓冲读取、增量 SHA-256 和可取消的后台解析。同一份不可变版本供预览、导出和原包补丁读取。TXT 用片表和累计行长索引，解码器在分块边界携带多字节状态。Markdown、Office XML、附件按物理块处理，语法跨块状态由解析器保持。检查单次分配、实际解压量、递归深度、临时盘空间和缓存预算，以可取消任务或明确错误处理异常输入。旧版 32 MiB 文件、24 MiB 工作区的全局阈值退出新模型。不可变块先在目标卷写临时文件、同步、验证并发布，再由事务引用。垃圾回收排除活动任务、检查点、可恢复草稿和正在制作的备份。

搜索按文稿块、记录与文本对象建立投影。FTS5 trigram 对长度至少三个 Unicode 字符的字面查询选候选。若物理切片分开索引，保留跨界三元组，选一个或多个候选三元组定位，再在原逻辑文本跨片核实整句。1～2 字用短词索引或有界分批字面扫描。规范化后的命中需映回原文，最终核验文稿修订、可见性及锚点。未赶上当前修订的索引项由当前脏内容补查。旧库结构没有这张 FTS 表。基线预算为 1 万文稿、10 万块或记录、已建索引的首批结果 P95 ≤ 300 ms，新编辑在 2 秒内可搜。[SQLite trigram 分词器](https://sqlite.org/fts5.html#the_trigram_tokenizer) · [性能基线](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/PERFORMANCE.md)

## 4. 从砚页迁入

旧配置默认位于 `%APPDATA%\YanYe`。SQLite 的 `PRAGMA user_version` 和业务 JSON 的 `schemaVersion` 分别判读。旧版的六张表是 `workspace(id,meta,ordering,legacy_sha256)`、`pages(id,body,edits)`、`fields(doc,name,value)`、`text_edits(doc,revision,splice)`、`txt_edits(doc,revision,patch)` 和 `commits(revision,operation_id,digest)`。[旧库定义、校验、恢复与压实](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/src-tauri/src/workspace.rs)

1. 记录源身份。以只读连接处理数据库，从 SQLite Backup API 得到含已提交 WAL 页的一致副本。在私有暂存目录读取该副本。协调旧配置目录的文件写入，或复核文件索引、原包及备份摘要，发现源在采集期间变化即重取一致快照。版本 0 仅接受空库，此时迁入旧 `workspace.json`。没有历史数据则按首次启动处理。版本 1 在副本上补齐 `txt_edits` 的语义，版本 2 直接按结构读取。未知非空或未来版本返回诊断并保留来源。[SQLite Online Backup API](https://sqlite.org/backup.html)
2. 区分业务 schema 1、2、3。按 `ordering`、页面字段、软删除和父子关系还原，重放按修订排序的 `text_edits`。旧 `body` 是 JSON 字符串，splice 以 UTF-16 单元计数，部分历史补丁只包含低代理项。以原始转义读入，拼接后再解码为 Unicode。TXT 还要应用 `set/unset` 和 `text/lineMap` 差分。保留原有提交号及操作摘要、外部文件读入时的摘要、草稿和关闭确认。未知可保留属性作为有版本的扩展载荷留存。[原生回归样例](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/src-tauri/src/native_tests.rs)
3. 在 `%APPDATA%\WenLan` 私有暂存工作区转为分块模型。录入字段、记录、节点等原有标识与其作用域。为无标识块和轴构建一次映射。同步导入 `file-library.json` v1 的文件 ID、最近顺序、根目录和绑定，登记 `file-backups/<file_id>.bak`、`workbook-sources/<uuid>-<sha256>.base`。遗失的外部文件保留绑定与草稿。缺失的必需原包明确标识依赖缺失，相关保真写回待原包核验后启用。
4. 检查 `integrity_check`、`foreign_key_check`、引用数、页序、树无环、各类实体数、正文及附件摘要，再验证界面可恢复活动页、收藏、折叠、回收站和未写回文稿。写完清单并同步，原子切换文澜活动工作区指针。重启根据阶段和摘要重试。工作区备份用 SQLite 一致副本配套固定其引用的不可变块，恢复在暂存目录完成同样校验。整个流程保留砚页原目录和现有外部原件。[旧迁移与强杀回归](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/test/workspace-database.test.mjs)

## 5. 文件写回与原包

目录浏览、移动和回收限定于已选择的根。通过本地对话框单独选择的文件由其绑定授权。文件名限 255 个 UTF-16 单元，校验末点/空格、控制字符、Windows 非法字符以及保留设备名，包括 `CONIN$`、`CONOUT$` 和 COM/LPT 的上标 ¹²³ 变体。逐级检查路径及父目录的 reparse point、联接和符号链接，保护应用数据目录及其祖先，并在实际读写前核验对象身份。大小写折叠匹配须按路径组件执行。Markdown 相对链接以已绑定的原文为基准，剥离片段和查询、百分号解码，在所选根内处理 `..`，解析最终目标后再核查边界。嵌入图片按文件头识别 PNG、JPEG、GIF、WebP、BMP、ICO。[文件边界与备份](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/src-tauri/src/files.rs) · [本地资源解析](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/src-tauri/src/markdown_assets.rs)

1. 固定输出文稿修订与原件摘要，流式生成同目录临时文件并同步。重读绑定文件，核对其身份和 SHA-256。字节未变时直接确认该修订，保留上一份真正变更前的备份。
2. 把写回意图、预期的旧/新摘要和暂存位置落库。变更已有文件时先生成并验证 `file-backups/<file_id>.bak` 和恢复所需的原件引用，在发布前再次校验源。系统允许时取得阻止并发写者的原生文件共享模式。目标变动、占用或无法确认时保留草稿及暂存件，交由用户重开或另存。新文件和“保存替换副本”采用不会覆盖同名文件的原子发布。当目标卷或共享方式无法提供预期的写回保证时，降为明确的另存操作。
3. 采取同卷替换，成功后核对新摘要并在事务中确认绑定的 `saved_doc_rev`。保存期间产生后续输入则继续显示草稿待写回。中断后若目标为新摘要则补登记。仍是预期旧摘要则保留可重试意图。目标缺失或两摘要都不符则进入冲突处理。新建意图的预期旧状态为空，目标尚未创建可排他重试。逐文件备份只保存覆盖前一份，与完整工作区备份各自恢复。

普通 OOXML 编辑、基于原包的版式替换副本，以及 XLSX/XLSM 原包补丁使用同一写回流程。原包以摘要固定，保存前校验 Zip 部件、内容类型与关系。未触碰部件保存原载荷，宏工程及依赖部件核对摘要。复杂对象涉及共享关系时验证完才能发布。VBA 只读解压并展示源码。原件已被外部程序修改时，经核验的工作簿原包仍可生成编辑副本。PDF 在旧版只生成副本，文澜将显式写回纳入同一备份和冲突流程，提取与合并默认排他另存。CSV 在旧版文件层单列许可，文澜需在文件中心同时覆盖打开、绑定、编辑、写回和另存。

DOC、RTF、ODT 通过 DOCX，XLS、ODS 通过 XLSX，PPT、ODP 通过 PPTX 交换。在私有临时目录和独立 LibreOffice 配置中转换，禁用宏，检查输入/输出头、实际类型及转换是否完整。受限子进程、可取消作业和临时目录权限作为新适配器的隔离设计。基线为 120 秒超时并终止进程树，转换完成后才进入原件替换。旧 DOC/XLS/PPT 检出 VBA 时取消覆盖，允许生成新文件。输出 XLS 要验证 65,536 行和 256 列的目标格式边界。参考版记录七种格式本地读回，DOC/XLS/PPT 另外经过 Microsoft Office 与 WPS 同路径回写。RTF 和 OpenDocument 格式的外部版式互验需另取证。[转换实现](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/src-tauri/src/format_conversion.rs) · [基线实测范围](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/FORMAT_RUNTIME.md)

## 6. 数据层验收

| 用例 | 可检查的结果 |
| --- | --- |
| 迁移 v1/v2 SQLite、schema 1/2/3 JSON、未 checkpoint 的已提交 WAL、嵌入 NUL、低代理补丁、TXT 行尾差分 | 新旧可见内容、顺序、标识映射、草稿、附件和原包摘要一致。非法父树、损坏或未知版本给出诊断。中断后重试不重复生成对象。 |
| 本地写入在提交前后被强制终止。满盘、占用、保存途中继续输入、同操作重复提交 | 重开恢复所有已确认修订。仍持有的未确认操作可按原操作 ID 重试；崩溃恢复承诺以已提交修订为界。同 ID 异内容报冲突。先前输出不清除后续输入的脏状态。 |
| 文件覆盖、外部程序更改、空变更、发布前后中断、另存抢占同名文件 | 原件或已核验备份可取回。缺少原包不能误报保真写回。外部内容比对、最近绑定及上一份备份符合意图阶段。 |
| 空白表访问末格、插删行列、排序和撤销。10 MiB 文本只改一个字。超过旧阈值的文件与工作区重开 | 无轴逐行预分配。未受影响的身份不变、公式正确。小改动增量量级回归旧样本“小于 1 KiB”的口径，单列固定事务开销。记录首屏及峰值内存。 |
| 1～2 字中文、长查询跨物理片、全半角、回收站、异步索引尚未完成、待删除对象 | 命中数、原文高亮与引用锚点正确。更新后的结果不混进旧修订。 |

总体选型、模块依赖和分步验收见[文澜 Step 0 架构方案](STEP-0.md)。
