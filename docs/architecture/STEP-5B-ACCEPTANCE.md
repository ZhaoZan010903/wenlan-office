# Step 5B · 流程图、BPMN 与矢量白板

本地验收对应 [Step 5A 发布提交 21642ff0](https://github.com/ZhaoZan010903/wenlan-office/commit/21642ff0f16ff0837f1727202c7ee7f2839e4a31) 之后的 `wenlan-canvas`。画布单位为逻辑文档单位，节点、端口、边、笔迹与组沿用领域 ID。可编辑对象、泳道归属、人工拐点、颜色和锁定状态是下一次编辑的输入。R 树与自动路径可从场景重建。[技术选型](STEP-0.md) · [本地数据](LOCAL-DATA.md) · [验收矩阵](BASELINE-MATRIX.md)

## 固定版本对照

砚页 0.10.0 的 `canvas.test.mjs` 共有 **5 条**用例。下表映射到 `crates/wenlan-canvas/tests/`。基线 JS 和外部工具均不参与运行时。[固定测试文件](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/test/canvas.test.mjs) · [原画布模型](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/src/modules/canvas-model.js)

| 参考断言 | Rust 证据 |
| --- | --- |
| 1. 连线跟随、重复连接、删除节点 | `editing.rs`。起点 (198,160)，终点从 (330,160) 移至 (430,160)。相同连接不增加历史记录。删除节点后 R 树和路由中移除相关边，撤销及重做保持身份与端口。 |
| 2. 屏外笔迹、适图与坏引用 | `editing.rs`。笔迹从 x=−900 跨到 250，含外边距宽度为 1198。400×360 视口的缩放小于 1，移动后坐标为 (−880,−90)、(270,440)。无效端点被拒绝。|
| 3. 标签换行与省略 | `rendering.rs`。中文“审批单”和“待处理”按原换行分别排一行。缩至 36×24 后保留一行并以省略号结尾。|
| 4. 模板追加、泳道带动归属节点 | `editing.rs`。交接模板追加在既有便签右侧，保留原件、两个泳道和两条边。移动一条泳道带动其归属节点及内部拐点，另一泳道的节点坐标保持原值。 |
| 5. Mermaid 泳道与标签转义 | `mermaid.rs`。LR 导出、两个 subgraph、匿名语法标识、中文边标及引号、竖线、方括号、井号、标签文本和换行的转义逐项核对。 |

## 编辑、检索与路由

- `tools::Canvas` 负责场景、命令历史和派生路由的一致性。事务批量应用，任一命令失败时保留原场景及撤销/重做栈。拖动按指针按下时的位置计算偏移，多次预览合并为一次可撤销编辑。显式取消和未提交手势析构均撤回预览。
- 图元覆盖六种基础形状、数据库、BPMN 任务、网关、开始/中间/结束事件和数据对象。水平、垂直及多泳道保留节点归属。每个新节点有四个带 ID 的标准端口，还可增加相对单位矩形中的自定义锚点。节点删除时同时处理相邻边和标签位置。泳道删除会将直接子节点移交父泳道；组解散时保留成员。模板支持基础流程、水平交接、垂直交接、BPMN 审批流。
- 自由笔迹按文档坐标采样，通过迭代 Douglas–Peucker 简化，工作量用尽时保留原采样点。擦除按笔划线段和笔宽命中，可用撤销恢复整条笔迹。对齐和间距计算可消费 R 树返回的近邻。分布操作固定首尾节点。
- R 树索引节点轮廓包围盒、真实路由线段和带宽笔划。点选和框选再按轮廓或线段核实。拖动查询新旧局部范围，用节点邻接表和可能阻挡的线段筛选需重算的边。自动路径在外扩障碍间建立正交通道，以长度、转折和交叉代价寻找路径；标签按折线累计长度上的比例锚定。
- 人工拐点把路由分为多段。预览最多用 2 级搜索窗口和 4,096 个网格点，定稿最多用 4 级窗口和 16,384 个网格点。在开放通道内求解；受预算或拥塞影响时返回 `NeedsAdjustment`，保留端点和人工拐点，供用户继续调整。`spatial_router.rs` 核对代价选择、非相邻受阻边、拥挤降级及几何命中。

## 显示与四格式交换

| 入口 | 内容、验证与边界 |
| --- | --- |
| `exchange::{write_json,read_json}` | 文澜版本 2 以 32 位十六进制字符串写出 128 位实体 ID，保留节点、端口、端点、人工拐点、标注锚点、分组、锁定、笔迹、方向及视口。读取和写出使用相同的 64 MiB 交换预算。重复 ID、跨节点错配端口、非有限或越界几何、坏引用及未知版本返回错误。砚页版本 1 可导入，已有 UUID 保留，旧字符串 ID 及缺省端口获得确定性 ID。旧文件自带的填色按作者色读取。|
| `render::{project,write_svg,write_png}` | 显示列表统一节点轮廓、线宽、箭头、字形、泳道及裁切。绘制使用 Corporate Clean 令牌或作者给定颜色。SVG 的路径经 svgtypes 校验；PNG 以相同几何经 vello_cpu 绘制，支持 1×/2×。实际可见区和适图使用相同的文字服务。 |
| 无头文字 | 默认使用随 crate 提供的 Unifont 16 像素字形，轮廓转入显示列表。缺字显示替代字形。通过 `TextService` 可注入其他测量与排版实现。SVG 中的字形为矢量轮廓；保留可编辑文字、所有对象 ID 和笔迹可用 JSON。 |
| `mermaid::{parse,to_mermaid}` | 白板导出使用临时语法标识，保留节点形状、边方向和标签、泳道 subgraph。Mermaid 多行标签按原基线折叠为空格。flowchart/graph 支持四个方向（TD/TB 同义）、分支、链、常见节点形状、虚/实/粗线、双向/无箭头及嵌套 subgraph。sequenceDiagram 支持参与者别名、消息/返回和自发消息、注释、激活、loop、alt/else、opt。兼容独立 flow/sequence 围栏及其固定校样。 |
| 围栏兼容性 | `Diagram::display_list` 保留围栏专用轮廓及线型。将梯形、平行四边形等围栏专用轮廓转为可编辑白板时映射为步骤图元。未知图种、插件、回调、外链和未实现的语法会给出分类与原始 UTF-8 字节范围，调用方可继续显示原文。输入上限为 1 MiB、4,096 个元素、32 层嵌套。 |

独立外验中，lxml 6.1.1 读得 SVG 的 50 条路径和 14 个裁切定义，`viewBox="-43 -48 856 336"`，引用闭合。Pillow 13.0.0 回读 856×336 和 1712×672 两张全不透明 RGBA 图，PNG 分别为 29,283 B 和 58,135 B。两图均含深色字形与白板青边缘。独立检查后已删除临时 SVG，证据目录为 `target/acceptance/step5b/`。单张 PNG 长边上限 16,384 像素，总量上限 16,777,216 像素，大图可按固定视口分片。

## 依赖

`wenlan-canvas` 唯一的工作区依赖为 `wenlan-model`。领域模型在已有形状编码后追加了三个 BPMN 编码，有对应二进制往返测试。工作区的 `unsafe_code = "forbid"` 适用于本 crate，wenlan-model 依赖树仅有自身。

| 直接依赖 | 锁定版本 |
| --- | --- |
| rstar / kurbo / svgtypes | 0.12.2 / 0.12.0 / 0.16.2 |
| vello_cpu / png | 0.0.5 / 0.18.1 |
| serde / serde_json | 1.0.229 / 1.0.154 |
| unifont / uuid | 1.1.0+data-15.1.05 / 1.29.3 |

`cargo tree -d --locked --offline` 保留既有的 kurbo 0.10.4/0.12.0/0.13.1、vello_cpu 0.0.5/0.3.0、png 0.17.16/0.18.1。画布直接使用 Step 3.5 的 kurbo/vello_cpu 代际。serde_json 开启浮点往返特性。UUID v4 用于新对象，v5 用于旧版字符串身份的确定性转换。

## Release 性能实测

Windows 本机为 Core i7-1165G7（4 核 8 线程），可见物理内存 16,969,424,896 B。两个场景在独立 Release 进程内各采 30 轮。分位数取排序后的最近秩，峰值工作集通过 Windows 的 PeakWorkingSet64 采集。拖动计时从开始手势到松手提交，包含局部索引更新、受阻边重算和撤销记录。每轮之间将节点移回原位，该重置过程在计时外。

| 场景 | P50 | P95 | 最大 |
| --- | ---: | ---: | ---: |
| 1,000 节点 / 1,500 边，开始手势至预览 | 0.20170 ms | 0.31970 ms | 0.32040 ms |
| 同一手势松手定稿 | 0.57610 ms | 0.83650 ms | 0.97710 ms |
| **同一手势开始至定稿** | **0.78890 ms** | **1.05160 ms** | **1.29690 ms** |
| 5,000 节点，重建索引 | 5.37820 ms | 7.89550 ms | 7.90150 ms |
| 5,000 节点，每批 64 次点命中 + 64 次视口查询 | 0.77480 ms | 1.32380 ms | 1.48280 ms |

表中数据来自源码冻结并完成工作区门禁后的复跑。拖动进程峰值工作集 8,458,240 B，首次建索引 6.033 ms。30 轮预览实际重算边 123 次，包含 30 次非相邻边受阻重算，定稿降级为 0。完整手势 P95 低于冻结的 50 ms 预算。此前事务加固后另一轮独立测量的完整手势 P95 为 1.56860 ms。5,000 节点进程峰值工作集 11,726,848 B。两项基准测量本地内核，GUI 提交及屏幕呈现时延归入后续桌面验收。

```powershell
cargo build -p wenlan-canvas --example routing_bench --release --locked --offline
.\target\release\examples\routing_bench.exe drag
.\target\release\examples\routing_bench.exe spatial
```

另有可选的真实时序图样张。设置 `WENLAN_CANVAS_EVIDENCE` 为忽略目录后，`cargo test -p wenlan-canvas --test mermaid --locked --offline` 生成 `sequence-review-1x.png`（385×659，19,242 B）。样张含消息和返回、自调用、激活、中文注释及嵌套片段。片段标题与生命线相交处以主题纸面底色留出文字空间。

## 本地验收门禁与磁盘

| 验收命令 | 实际结果 |
| --- | --- |
| `cargo fmt --all --check` | 退出 0，8.18 s。 |
| `cargo check --workspace --all-targets --locked --offline` | 退出 0，0 编译警告，28.50 s。 |
| `cargo test --workspace --locked --offline` | 退出 0，309 通过 / 0 失败 / 10 忽略，74.63 s。10 项沿用此前桌面输入法与外部 Office、LibreOffice 测试条件。 |
| 独立空 `CARGO_TARGET_DIR` 下 `cargo test -p wenlan-canvas --locked --offline` | 退出 0，32 通过 / 0 失败 / 0 忽略，0 编译警告，84.65 s。 |
| `cargo build -p wenlan-canvas --example routing_bench --release --locked --offline` | 退出 0，27.00 s。两个场景各以独立进程运行并正常退出。 |

32 个画布测试包括编辑与旧版 JSON 6、事务和缓存不变量 5、R 树与路由 7、显示与交换 5、Mermaid 9。wenlan-model 另增 1 条 BPMN 编码往返。扫描 `crates/wenlan-canvas` 的全部 Rust 源码、示例与测试得到 0 处 unsafe、0 处 todo!、0 处 unimplemented!。工作区门禁原始记录位于 `target/acceptance/step5b-final/`，冷编记录位于 `target/acceptance/step5b/`。

冷编通过后立即运行 `cargo clean --target-dir …/target/step5b-cold`，删除 1,553 个文件、474.5 MiB，已核对临时目录消失。最终 target 文件长度合计 **10,507,235,248 B（9.786 GiB）**。本步留存三张压缩 PNG，合计 106,660 B，全 target 中 BMP 数为 0。固定参考文件的临时下载已移除。上一步验收停点为 7.439 GiB，本步常规目录包含新增的调试构建与 Release 基准。
