# 文澜 WenLan · Step 0 本地桌面架构决策

2026-11-26　|　Windows x64 首发　|　架构已批准冻结，视觉基准为 Corporate Clean

**采用 iced 原生窗口、Vello 二维绘制、Parley 段落排版与文澜自己的分页器。** 屏幕、打印预览和 PDF 导出消费同一份已经定位的字形和图元。外来 PDF 交给 Hayro 解释和渲染，页面及批注用 lopdf 改写。工作区采用 SQLite 单写者和稳定对象 ID。七种旧 Office 格式通过本地 LibreOffice 子进程转换。

本轮产物是三份可独立评审的设计文档。本文给出技术选择、模块边界、算法和验收门槛。[本地数据设计](LOCAL-DATA.md)给出表、键、迁移和写回时序。[功能与夹具矩阵](BASELINE-MATRIX.md)逐项对应六类磁盘文件、五类创作应用、原应用往返用例和新增验证。

## 1. 基线与交付边界

| 决策依据 | 对文澜的约束 |
| --- | --- |
| 本地参考仓库 HEAD 为 `18992374c93e112b5106a53002bc267c2ca5d338`，该提交的包版本为 `0.10.0`。以提交对象读取指定资产 | 同时保留早期规格的产品目标、后期版本的实测范围、源代码中的保护分支。对有出入的记载，功能完成度按具体输入、操作、成品和复开断言认定。[固定提交](https://github.com/ZhaoZan010903/yanye-office/tree/18992374c93e112b5106a53002bc267c2ca5d338) |
| 本地文件和工作区文稿分别对应磁盘文件、项目树中的持续创作 | 磁盘标签的自动保存只确认草稿。Ctrl+S 通过摘要核对、备份和文件替换后才显示已写回。工作区文稿以 SQLite 事务提交为确认点。文件导入为文稿及文稿导出为文件都有明确的来源、目标和修订。[产品规格](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/PRODUCT_SPEC.md) |
| 本期发布纯本地桌面程序 | 新仓用 Cargo 构建，应用代码、格式适配、排版和绘制使用 Rust。默认路径只使用本机字体、数据和资源。Windows 系统接口、随包静态编译的 SQLite C 库、旧格式所需的 LibreOffice 是明确的原生依赖。轻量包使用本机转换器，完整离线包含转换器及许可。安装包由打包工具消费 Cargo 产物。[原转换运行时](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/FORMAT_RUNTIME.md) |
| 复用格式语义、设计规范和验收数据 | 用户机器无需 Node.js、Chromium、WebView2、DOM 或 Office 才能编辑现代格式。原 JS 驱动迁为 Rust 场景及 Windows 原生自动化，Office/WPS/Typora/Poppler 留在装有相应软件的验证机。范围内只有本机对象 ID 和本机修订，服务端、同步、账号权限、多人光标暂缓。 |

## 2. GUI、二维渲染与 PDF 决策

| 候选 | 对中文编辑、网格、画布和打印的判断 | 决定 |
| --- | --- | --- |
| **iced** | 原生窗口提供输入法组合事件、光标矩形和焦点。自定义 Widget 处理选择、滚动、命中和输入，wgpu Primitive 可使用窗口的设备及队列。Ribbon、属性栏、菜单和状态栏用常规控件，文页、网格和画布分别用一个专业视口。复杂段落及分页由业务引擎提供。 | **采用。** 三类专业视口可同时沿用同一套窗口事件和纹理合成协议。[iced 着色器接口](https://docs.rs/iced/0.14.0/iced/widget/shader/trait.Primitive.html) · [iced 输入法协议](https://github.com/iced-rs/iced/blob/0.14.0/core/src/input_method.rs) |
| **GPUI** | 面向编辑器，支持 marked range、UTF-16 选区和选区边界查询，Windows 有原生绘制实现。用于单一重型文本编辑器很合适。集成文澜多种视口时，仍需实现 GPU 资源桥接、软件路径及屏幕外打印协议，再验证几何和输入一致性。 | 次选。如果 iced 在真实中文输入法或候选窗定位上出现无法修复的缺陷，用相同样本比较。更换窗口壳不触及模型和分页器。[GPUI 输入接口](https://docs.rs/gpui/latest/gpui/trait.EntityInputHandler.html) · [GPUI Windows 实现](https://github.com/zed-industries/zed/tree/main/crates/gpui_windows) |
| **Slint** | 声明式控件适合菜单、设置和属性面板，提供原生窗口和多种后端。复杂文页、任意形状命中、二维范围选择仍需自绘。Slint 将其 Vello 后端标为实验性；采用 Skia 会引入 C++ 工具链或预编译库。分发许可需按项目模式核对。 | 保留为控件框架评审备选。[Slint 渲染后端](https://docs.slint.dev/latest/docs/rust/slint_interpreter/) · [Slint 许可选项](https://slint.dev/pricing) |
| **Vello 家族** | GPU 处理画布路径、网格线和页面图元，CPU 后端可重放同一显示指令。上游把原 compute 版列为研究实现，Sparse Strips 是 GPU 方向，CPU 实现成熟度更高。 | **采用 Sparse Strips。** 优先建立 GPU 与 CPU 两份可比对的页面样张，GPU 后端失败时仍可操作及保存。[上游后端说明](https://github.com/linebender/vello#choose-a-renderer) |
| **Skia** | 栅格、文字、PDF 设备成熟，适合允许大型原生绘图库的产品。Rust 绑定实际链接 Skia C++，版本、下载及离线构建增加一套维护责任；换用 Skia 仍需编写 Word 的节、栏、浮动及脚注分页规则。 | 不进入默认依赖。[rust-skia 构建说明](https://github.com/rust-skia/rust-skia) |
| **Hayro + lopdf** | Hayro 解释并栅格化外来 PDF。解释层可捕获字形运行，应用需建立文本次序、Unicode 映射、四边形和搜索索引。lopdf 操作对象树、批注与页关系。两者读取同一固定修订。 | **采用。** 复杂透明度、字体、缺损 CMap、扫描件、旋转与裁切进入实样门槛。[Hayro](https://github.com/LaurenzV/hayro) · [解释器设备接口](https://github.com/LaurenzV/hayro/blob/main/hayro-interpret/src/device.rs) · [lopdf](https://github.com/J-F-Liu/lopdf) |
| **pdfium-render** | PDFium 提供成熟的页面渲染、字符位置及文本查询。Rust 包通过 FFI 调用原生 PDFium，静态链接也需构建 C++ 库，动态方式还要按 ABI 交付本机二进制。 | 留作验证机上的独立渲染对照。发行版采用 Hayro；渲染差异按样本修复或标注可见限制。[pdfium-render 加载与链接](https://github.com/ajrcarey/pdfium-render) |
| **Parley / cosmic-text** | 两者均处理字体、复杂文字与换行。Parley 的字形运行、簇和行度量适合送往屏幕、PDF 与命中测试。cosmic-text 的缓冲区编辑和字形缓存对控件有价值；两者上层都需要独立的 Word 分页器。 | **正文统一采用 Parley + Fontique。** 普通 iced 控件可保留其内部文本栈，文件内容有一个排版权威。[Parley](https://github.com/linebender/parley) · [cosmic-text](https://github.com/pop-os/cosmic-text) |

**Step 3.5 Windows x64 锁定版本**。同一 HWND 的 iced 控件和文稿视口共用 wgpu Device、Queue 和呈现帧。下表按 Windows 目标的 `Cargo.lock` 与 `cargo tree -d --locked --offline` 核对。

| 边界 | 实际版本 | 交换方式 |
| --- | --- | --- |
| 窗口与事件 | iced 0.14.0、iced_winit 0.14.1、winit 0.30.13 | 逻辑 DIP、显式焦点、窗口缩放事件 |
| GPU 合成 | iced_wgpu 0.14.0（[窗口绑定组上限单行补丁](../../vendor/iced_wgpu/WENLAN.md)）、wgpu 27.0.1、vello_hybrid 0.0.5 | 同一设备的离屏纹理作为 iced Primitive 的采样源，像素读回只在验收截图使用 |
| CPU 重放 | vello_cpu / vello_common 0.0.5、peniko 0.5.0、kurbo 0.12.0 | 同一显示列表；完整软件窗口由 iced_tiny_skia 0.14.1 呈现，其内部使用 kurbo 0.10.4 |
| 正文排版与字体 | Parley / Fontique 0.7.0、skrifa 0.37.0 | Parley 产出字形位置、字体字节、面索引和字素几何。swash 0.2.10 另依赖 skrifa 0.44.0，私有类型止于库边界 |
| PDF 引擎的后续接入 | Hayro 0.9.0 声明 vello_cpu ^0.3、kurbo ^0.13；hayro-font 0.5.0 声明 skrifa ^0.49。Krilla 0.8.2 声明 skrifa ^0.42、tiny-skia-path ^0.12 | Step 5A 通过渲染所得像素和文澜坐标传递 PDF 页面。Step 5C 向 Krilla 提供字体字节、face index、字形 ID、定位与 Unicode 簇。两者属于后续验证范围。[Hayro](https://docs.rs/crate/hayro/0.9.0) · [hayro-font](https://docs.rs/crate/hayro-font/0.5.0) · [Krilla](https://docs.rs/crate/krilla/0.8.2) |

iced 在初始化时选择窗口 compositor。Surface 丢失由 iced_winit 重建窗口表面，Device 丢失时本地启动器从内存管道恢复编辑会话并重建设备。再次失败转入 Vello CPU 与 tiny-skia。探针工具栏可在同一窗口切换页面重放后端，`--software` 指定整个窗口的软件呈现。[iced_wgpu](https://docs.rs/crate/iced_wgpu/0.14.0) · [Hybrid](https://docs.rs/crate/vello_hybrid/0.0.5) · [CPU](https://docs.rs/crate/vello_cpu/0.0.5)

## 3. Cargo Workspace 与模块责任

以下是目标布局。Step 1 在模型层开始建立可编译成员，其余成员在所属步骤加入真实实现。全部 crate 名以 `wenlan-` 开头。

```text
wenlan-office/
├── Cargo.toml                  workspace、公共版本、成员和 lint
├── Cargo.lock                  桌面产品的可重复依赖图
├── rust-toolchain.toml         验过的 Rust 工具链和 Windows 目标
├── crates/                     各成员含 Cargo.toml、src/ 和所属 tests/
│   ├── wenlan-model/           ids、workspace、document、sheet、base、deck、board、drawing
│   ├── wenlan-calc/            axis、sparse、formula、dependency、rules、pivot、print
│   ├── wenlan-ooxml/           opc、preserve、docx、xlsx、pptx、vba、compare
│   ├── wenlan-doc/             text、markdown、shaping、pagination、display、output
│   ├── wenlan-pdf/             reader、tiles、text_layer、annotations、pages
│   ├── wenlan-canvas/          shapes、ports、router、spatial、tools、exchange
│   ├── wenlan-storage/         sqlite、migration、journal、search、files、assets、conversion
│   └── wenlan-app/             main、shell、commands、views、platform/windows、renderer
├── fixtures/                   固定提交来源、授权、哈希、输入与期望，独立于当前用户目录
├── benches/                    基准输入说明与场景数据，由相应 crate 注册执行目标
├── tests/interop/              Windows 原应用造样、同路径重开、语义和像素核对
├── packaging/windows/          安装包、便携 ZIP、离线资源清单
└── docs/architecture/          本文、本地数据设计、功能与夹具矩阵
```

| Crate | 直接内部依赖 | 核心外部依赖或系统接口及职责 |
| --- | --- | --- |
| `wenlan-model` | 无 | **仅 std**。强类型 ID、实体、操作数据、绘图值类型、内容校验。定义带版本、标签和长度的领域值编解码，用 std::io 对 ID、五类模型的独立对象或编辑操作作往返，供后续操作日志复用。Step 1 同时验证六类元数据、损坏输入、未知版本及引用完整性；磁盘格式和历史 JSON 由外层映射。由外层注入 ID 和时间，使模型测试可确定重放。 |
| `wenlan-calc` | model | 标准库集合、稀疏轴顺序树、自有公式语法树和求值器；需要批量并行时用 `rayon`。保存公式原文、相对或绝对语义、具类型的结果和错误。输出分页单元格范围、断点与图表数据。 |
| `wenlan-ooxml` | model，可按表格导出调用 calc | `zip`、`quick-xml`、`cfb`、`encoding_rs`。按 OPC 关系读取；保留未知 XML 与二进制部件，实施部件补丁；解读 MS-OVBA 源码流。导入导出使用流或可 seek 的源，不持有 GUI 或 SQLite 连接。[ECMA-376](https://ecma-international.org/publications-and-standards/standards/ecma-376/) · [MS-OVBA](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-ovba/) |
| `wenlan-doc` | model、canvas（图形围栏） | `parley`、`fontique`、`skrifa`、`pulldown-cmark`、`syntect`（纯 Rust 正则后端）、`encoding_rs`、`chardetng`、`krilla`。拥有源文件编辑、字体选择、分页、字形布局和通用 PDF 输出，原生数学与图形按固定语法夹具实现。 |
| `wenlan-pdf` | model | `hayro`、`hayro-syntax`、`hayro-interpret`、`lopdf`。负责既有 PDF 的页面、字形位置、批注与重组。对大文件采用随机访问或受控的不可变快照，明确底层必须驻留的索引或对象。 |
| `wenlan-canvas` | model | `rstar`（空间查询）、`kurbo`（几何）、`svgtypes`（路径解析）、`png` 和 `vello_cpu`（高清离屏图）、`serde_json`（版本化交换 DTO）。节点几何、端口、笔迹、标注、路由、SVG/PNG/JSON/Mermaid 共用同一场景。文字通过注入的测量与字形服务获得，避免反向依赖 doc。 |
| `wenlan-storage` | model | `rusqlite`（bundled、backup，构建验证 FTS5 trigram）、`uuid`、`sha2`、`tempfile`、`serde`、`serde_json`、`windows`。负责命令幂等、迁移、流式文件、附件、原包备份及转换子进程。适配器从它取得不可变输入、暂存输出，由它发布最终文件。 |
| `wenlan-app` | model、calc、ooxml、doc、pdf、canvas、storage | `iced`（advanced、wgpu 和软件渲染配置）、`vello_hybrid`、`vello_cpu`、`wgpu`、`windows`、`tracing`。组合 GUI、文件对话框、输入法、物理打印、后台任务和本机可访问性。运行时按活动标签加载重型资源。 |

**契约。** `model::drawing` 只描述 PageBox、变换、剪裁、路径、颜色、位图引用、字形运行和命中锚点。字体及图片通过只读资源句柄提供。业务 crate 输出显示列表或描述页面的几何，上层组装适配器。工作区 DTO 在 storage，Office/XML DTO 在 ooxml，JSON 交换 DTO 在各交换边界。模块内部的 GPU 类型、SQLite 主键细节和序列化框架不会进入领域 API。壳层按文稿修订调度解包、重算、索引与排版，返回可见区域增量；快速编辑使旧修订失效，保存则钉住发起时的修订，编辑可继续。

## 4. 中文 IME、命中与原生界面

1. 文档、公式栏、单元格编辑框、幻灯片文本框和白板标签共用文本输入会话。`Opened → Preedit* → Commit → Closed` 描述主要事件；每个会话可多次组合提交，也可取消。预编辑只占临时标记区，支持改选候选和覆盖选区。Commit 替换原选区并产生一次可撤销操作。普通键入与 IME 提交只选一个文本来源，Esc、切标签、撤销、失焦均有明确的组合态结束规则。
2. 命中直接查询排版结果的字形簇和行框，区分字素边界、双向文本的前后亲和性、UTF-8 字节与 Windows UTF-16 位置。冻结窗格、滚动、页间距、视图缩放最终映射为**窗口逻辑光标矩形**，重绘时向 iced 更新。跨屏 DPI 切换重新计算。仅当真机测试证明上游接口不足时，同一输入会话改接 Windows TSF；实现读写锁、选区映射、布局通知与 `GetTextExt` 屏幕物理矩形，同一窗口同一时刻只有一个组合输入宿主。[iced Shell](https://github.com/iced-rs/iced/blob/0.14.0/core/src/shell.rs) · [iced 的 winit 适配](https://github.com/iced-rs/iced/blob/0.14.0/winit/src/window.rs) · [TSF GetTextExt](https://learn.microsoft.com/en-us/windows/win32/api/textstor/nf-textstor-itextstoreacp-gettextext)
3. 验收用微软拼音及可用的第三方中文输入法，在 100%、125%、150%、200% 缩放、左侧副屏负坐标、跨屏拖动、分页滚动和冻结格 F2 中选词。记录候选框贴近当前行、一次提交一次撤销、焦点归还和文件重开后的字符。辅助功能通过 Windows UI Automation 暴露 Ribbon 的角色与选中状态、活动编辑区文本范围、虚拟网格的坐标和值；键盘定位可请求一个屏外单元格进入可见区。
4. 在独立的 Step 3.5 探针中，于同一 Windows 窗口验证 iced_wgpu 0.14 与 vello_hybrid 的同帧合成、微软拼音候选窗随滚动/缩放/跨屏跟随及单次撤销。通过后才能全面铺开 UI。IME 跟随失败即启用 Windows TSF 路径复测；GPU 合成失败单独修正设备、纹理和队列适配。 保留 F10、方向键、Home/End、Esc 回焦、Ctrl+F1、Ctrl+S/Shift+S 和窄窗口键盘验收。文档字号和纸张取自原文件。[Ribbon 操作规范](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/OFFICE_RIBBON.md)

**Windows 输入宿主的回退依据。** iced_winit 0.14.1 的 `Window::enable_ime` 用逻辑光标矩形和 purpose 缓存更新条件。仅系统 DPI 改变、逻辑矩形相同的帧会跳过更新。winit 0.30.13 的 Windows 实现仅在收到该调用时把坐标乘当前 DPI，写入 IMM32 的候选区。使用 TSF 时，系统能按 UTF-16 选区查询当前屏幕物理矩形，窗口移动及 DPI、滚动、冻结或缩放变化均通知布局更新。`--iced-ime` 保留单独的原生路径作复测对照。[iced_winit 窗口源码](https://docs.rs/crate/iced_winit/0.14.1/source/src/window.rs) · [winit Windows IME](https://docs.rs/crate/winit/0.30.13/source/src/platform_impl/windows/ime.rs)

Step 3.5 架构验收通过，Windows 使用单一 TSF 宿主。在本机 Windows 11 build 26300.9974 上，微软拼音保持预编辑且仅滚动正文时，文澜准确上报了新的 `GetTextExt` 矩形。增发 WinEvent 后候选条仍停留在旧位置，同机 Microsoft Edge 的真实候选条也表现相同。继续输入或移动文澜窗口即可重新定位。此项记为本机现代微软拼音系统行为边界，Step 6/7 在编辑器中评估组合区域滚出视口的策略。测量与复现见[探针验收记录](STEP-3.5-ACCEPTANCE.md)。

### Corporate Clean 主题映射

| 语义 | 文澜浅色主题 |
| --- | --- |
| 壳层、侧栏、工具栏 | `#f8fafc` |
| 文档画布、卡片、弹层 | `#ffffff`。卡片与弹层使用 1 px `#e5e7eb` 边框及轻阴影 |
| 悬停、选中背景 | `#f1f5f9`、`#eff6ff` |
| 分割线、输入框强边界 | `#e5e7eb`、`#d1d5db` |
| 正文、次要文字、需加深的小字 | `#0f172a`、`#64748b`、`#475569`。普通文字与实际底色对比度至少 4.5∶1。次要文字配壳层底约 4.55∶1，悬停与选中底的小字改用 `#475569`（约 6.92∶1 与 6.96∶1） |
| 主按钮、链接、激活、键盘焦点环；交互高亮 | `#1e40af`；`#3b82f6` |
| 成功、警告、危险 | `#10b981`、`#f59e0b`、`#dc2626`，同时显示图形与文字；浅底上的状态小字取合格的文字令牌 |
| 文件与模块 | Word 蓝 `#185abd`、Excel 绿 `#107c41`、PPT 橙红 `#b7472a`、PDF 绯红 `#b42318`、Markdown 紫 `#6941c6`、TXT 蓝灰 `#475569`、白板青 `#0f766e`、多维表紫 `#7e3aa1` |

模型绘图指令保存语义色引用，壳层通过完整主题映射注入 RGBA。绘制原语与业务视图禁止硬编码 UI 色值。将来深色主题提供同一组角色，显示列表、命中位置及文档内作者指定的颜色继续沿用。[StyleKit · Corporate Clean](https://www.stylekit.top/zh/styles/corporate-clean) · [WCAG AA 文字对比度](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html)

## 5. 稀疏网格、公式和多视图

**例子。** 新建空表用一个行段描述 1,048,576 行、一个列段描述 16,384 列。用户只在 A1 和 XFD1048576 输入内容，库内出现两条单元格记录。每个逻辑行和列从创建时便有身份，包括尚未写过的空行空列。行键取全局唯一的行段 ID 和段内不变偏移，列键同理。插行可切开旧段、加入新段，引用旧行的公式仍能找到原身份。当前 A1 地址从轴段顺序得出。删除、撤销、复制工作表及越过格式上界各有不同的标识规则。[表、索引和插行示例](LOCAL-DATA.md)

删除轴段的 tombstone 随撤销历史压实回收。仅当已越过撤销/重做与恢复检查点的保留边界、所有持久引用都已释放或转成稳定失效标记时才能回收，历史 ID 不复用。插行挤出末行或插列挤出末列时，整列/整行继承的默认空白样式不构成有效对象；实际值、显式局部样式、合并、批注和锚定对象仍须检查。

| 操作 | 算法与成本控制 | 验收 |
| --- | --- | --- |
| 远端跳转、非等高滚动 | 轴顺序树维护逻辑长度、可见数和像素前缀和，隐藏行仍占逻辑地址。在树上按 rank 或像素查位置，约 O(log S)，S 为轴段数。按可见区加小幅预取查单元格，用批次绘制网格、文本、选区；冻结窗格用分区剪裁。只为当前编辑格提供输入会话。瓦片失效键含结构、数据、样式、缩放及字体修订。 | 写入并重开 XFD1048576，能跨冻结行列选区、F2 中文编辑、定位 BTT100000；再测空表首屏、远端跳转和压缩后很小但解包后很大的工作簿。滚动耗时随可见内容和失效块变化。 |
| 表达式绑定、改名与填充 | 词法/优先级解析成含常量、运算、函数、点和范围引用的 AST。用 SheetId 和行列身份绑定，保留原公式、两个方向的相对/绝对位、引用端点扩展语义。复制时用源/目标逻辑坐标差重绑定；插删按表格结构规则平移、缩区或产生 `#REF!`。整表排序、矩形排序和只过滤视图各自定义值、格式、行身份及引用的变更。 | 改名含空格和单引号的工作表、删除表、混合 `$A1/B$2`、跨表引用、复制填充、插删范围端点和撤销，分别核对结果和重开后的公式文本。 |
| 增量重算 | 单格依赖用正反向边，范围与整列依赖用区间索引，编辑一个格只标脏相交依赖及其后继。迭代调度实际依赖子图，记忆计算结果；IF/IFERROR 保持短路，用活动依赖区分未执行分支与循环。环路产生兼容错误并传播，后续修复可恢复。聚合迭代非空值与空洞长度，处理条件匹配空白的基数，避免整列展开成逐格依赖。 | 原用例每个输入的数值、类型、错误码、空值、舍入行为逐个匹配；增加不受影响区域的求值计数、长链、实际循环及取消重算，旧修订结果不得发布。 |
| 透视、切片器、图表、规则与打印 | 从相同数据修订构造字段字典、层级聚合缓存、筛选成员与报告区域，分别保留源数据、缓存和报告身份。单个/全部刷新用新缓存原子替换，取消保留旧报告。条件格式、验证、合并区、批注、系列及打印区域由范围索引查询。分页扣除重复标题、边距、标题列，按真实行高/列宽和打印比例计算，选页仅生成所需页。 | 同文件测试透视总计 62 → 76 → 78 → 140。核对切片器和图表在原应用仍可选择与编辑；多区域、连续页码、2–3 页 A4 输出、分页边界的合并区及标题重复位置都要复验。[原生透视测试](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/test/pivot-roundtrip.ps1) |
| 多维表格 | 定义字段、选项、记录、记录值和本地关联边。表格、看板、日历只是同一修订的三种查询结果，按索引分页。拖卡更新该 RecordId 的分组值，日期和计算字段通过同一变更通知刷新。人员字段存本地值。 | 以 1 万记录、12 字段在三种视图核对 RecordId，新设多选字段并重开。JSON 往返保留类型、记录和视图；CSV/XLSX 交换二维值，明确关联显示值、日期和空值的导入规则。 |

## 6. 排版、印刷、PDF 与其他专业引擎

### 从 DOCX 段落到打印纸

1. **规范化单位、字体和结构。** 保留 OOXML 原始 twip、半磅字号、EMU 与关系 ID。内部用有符号 64 位带单位长度存页面和对象几何，例如 1 pt = 12,700 EMU，1 twip = 635 EMU，渲染边界才转换为 DIP 或 PDF pt。将节属性绑定正确的段落标记或文末，解析样式继承、主题和中西文字体、栏宽栏距、页眉页脚继承。记录确切字体文件、face index、变体轴与回退选择。缺字或嵌入受限时用许可允许的替代字体并标记受影响页。
2. **划分段落与版面。** Parley 输出双向文本、字形簇、换行机会和行度量；文澜补充中文禁则、标点、文档网格、制表位、段前后距及精确行距。OMath 转为分式、根式、上下标等数学盒，用字体 MATH 度量定位；模型保留可编辑的原生公式树和原 XML。段落、表格、浮动锚点、脚注、修订标记各自提供可分割范围与源锚点。
3. **按节、栏、页放置。** 先确定奇偶/首页纸型、方向、页边距和页眉页脚，再按纵向可用空间填充栏。处理连续节与新页/奇偶页起始、分页符、与下段同页、孤行控制、跨页表格及重复表头。浮动框按参考系和环绕区域修改可用行宽，脚注占本页底部并可续页，尾注按节或文末放置。行号依据最终折行及重编方式绘制，底色和边框按页、节设置。修订使用显式视图，导出沿用参考稿的最终视图规则。
4. **收敛与增量。** 第一轮产生页断点、书签目标及脚注分配，回填 PAGE、NUMPAGES、REF、TOC 后从最早受影响位置重排。缓存键包括内容、样式、字体和页面规格；边界签名包含节/栏、续排表格、待放浮动物与脚注。与前一版同位置边界和剩余输入都相同时复用后续页面。检测重复状态并限制迭代；未收敛时保留诊断和可操作草稿。导出固定同一修订并等到所选页面可靠，不能将尚在变化的页码当成最终结果。
5. **出图和物理打印。** 每页生成带页序、纸盒、裁切、矢量路径、图片、字形 ID/字簇/原文映射的显示列表。Vello 重放到屏幕；Krilla 的定位字形接口生成可搜索的子集字体文本、矢量和链接。PPT 使用实际页幅，新稿默认 16∶9；放映时间线和静态 PDF 的导出状态各自明确。表格取 calc 的分页范围进入同一显示协议。物理打印采用 Windows Print Document Package API，以 XPS 固定页重放相同几何，通过打印机能力和 PrintTicket 处理纸盒、方向及可打印区；适配缩放只应用一次。打印预览列出裁切或缩放后的有效纸面。[Krilla 页面绘制与字形接口](https://docs.rs/krilla/latest/krilla/surface/struct.Surface.html) · [Windows Print Document Package API](https://learn.microsoft.com/en-us/windows/win32/printdocs/tailored-app-printing-api)

**校样。** 固定字体、页面设置、页码域更新状态和打印驱动。逐页核对页数、方向、行断点、脚注所属页、书签被引用文字、PDF 可复制文本以及页面几何。对原用例的浮动框校验左 210、上 12、宽 160、高 48 pt，沿用原脚本的 1 pt 容差。字形抗锯齿采用对齐后的栅格差异，不能用整页相似度掩盖文字错行或锚点失配。30 页测首屏，200 页另测最后一页收敛时间。[Word 原应用校样](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/test/word-objects-native.ps1)

### 六类格式的读、改、写

| 引擎路径 | 关键实现决策 |
| --- | --- |
| 原生 OOXML | 建立 OPC 部件清单、内容类型表和关系图，按部件流式读；导入时将已识别对象关联到来源部件和 XML 范围。常规编辑对拥有的节点生成最小修改，复杂外来内容保留未知属性、命名空间和关系。保存前验证重建的引用闭包。遇到会损伤复杂内容的编辑，在文件中心提供原件预览、保留版式替换副本等路径。 |
| 模板、XLSM 与旧格式 | 保留版式替换从磁盘原件预览命中，可跨文字 run，使用首个命中字形样式；保持域、公式等边界，排他另存副本。XLSM 基于已核验原包改普通常量和必要重算标志，保护表、公式、数组、透视结果按原规则处理。整包签名仅阅，VBA 源按项目代码页和 MS-OVBA 模块偏移只读展示。未改 ZIP 部件按**解压后字节**比对，宏工程另算 SHA-256。七种旧格式经独立 LibreOffice 配置、禁宏、可取消转换，返回现代格式编辑或明确另存原扩展名。[模板与宏边界](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/LOCAL_OFFICE.md) |
| 外来 PDF | 阅读优先可见页及相邻缩略图，按修订、页 ID、比例、旋转缓存瓦片。解析 Outlines、命名目标、页标签与文本，区分字体映射缺失及扫描页。文字选区、检索命中与 QuadPoints 同用原始页面坐标，经 CropBox、Rotate、UserUnit 和视口矩阵正逆转换。高亮写标准 Highlight/QuadPoints，便签写 Text 注释及兼容外观。重排、删除、提取、合并维护 Page 树、继承属性、资源、批注 /P 和仍有效的目录目标。已签名原件变更转为标明影响的独立副本。 |
| Markdown、TXT | Markdown 的可编辑源文是权威数据，块解析保留字节范围、标记和换行。阅读视图操作产生最小源补丁，结构变化重解析受影响块；脚注各返回入口、引用定义及大纲维护反向索引。两种视图可在长文中只布局可见块，源码/阅读切换保留光标及历史。代码高亮加载本地语法表，核对参考版 192 种登记语言和实际着色夹具。Step 5 将 Markdown 数学和 Word OMath 映射至共用数学盒与 OpenType MATH 度量，使用同一字形与几何渲染。Mermaid 首批完整验证约定的常用子集：flowchart 的方向、节点形状、标签、分支、箭头和 subgraph；sequenceDiagram 的参与者、消息/返回、注释、激活及 loop/alt/opt。独立 flow、sequence 围栏继续沿用原夹具。其他图种、插件和未知语法保留可编辑原文并显示范围提示。 TXT 的 Piece Table 以不可变原件字节片和增量缓冲片为叶，树索引累计字节、行终止符和解码检查点；跨片处理 CRLF、UTF-16 代理对、GB18030 四字节序列。BOM 优先，无 BOM 结合有效性和统计探测提供预览。显式转码检查不可表示码点和往返损失，未编辑片可直接复制原字节。 |
| 画布和演示 | 每个节点/端口具备几何和稳定锚点，R 树索引包围盒并查询拖动相关障碍。对障碍外扩留边、按可见通道建立正交搜索图，用距离、弯折与交叉代价寻路；保留用户拐点，拖动时优先重算相邻/受阻的边，复杂布局先给预览并在松手后定稿。拥挤无通路时保留端点和人工修改入口。标注跟随边的路径位置。分组锁定和泳道移动以命令事务更新。基础流程、BPMN、模板、手绘、SVG/PNG/JSON/Mermaid 复用场景。演示以母版→版式→页→对象的继承、稳定目标 ID 和时间线支持逐段单击、贝塞尔运动路径及备注；编辑、全屏与导出共用对象几何。 |

### 大文件的实际边界

文件 I/O 从打开时就提供有界的读、可 seek 的原件快照和后台增量 SHA-256。Office ZIP 先读中央目录和关系，推迟无关部件；大型 sheet XML 为一次顺序解码建立磁盘稀疏索引，首屏可以先就绪，尚未解析的远端定位显示进度。跨表计算可指明数据未就绪。PDF 解释器或写出库对整份对象及资源的内存要求需要单独采样；`krilla::Document::finish` 的当前接口返回完整字节缓冲，单纯换成缓冲文件句柄无法消除此峰值。对超过预算的输出，使用分批写部件、磁盘暂存字体子集和交叉引用、最终流式组装的 PDF 写出适配器；两种写出路径用同一字形与页序夹具验收。对复杂 PDF 阅读使用只读文件映射或磁盘快照和有限并发解码，无法有界处理时取消任务并保留原件。记录真实占用、首屏和完整处理三个指标。[Krilla 写出实现](https://github.com/LaurenzV/krilla/blob/main/crates/krilla/src/document.rs) · [Hayro 已知边界](https://github.com/LaurenzV/hayro)

## 7. 风险、处置与验收

| 可能阻断发布的风险 | 应对和失败后的路径 | 负责步骤与通过证据 |
| --- | --- | --- |
| 微软拼音在混合 DPI、滚动或冻结格中错位，组合文本重入两次 | 保存窗口坐标到设备坐标的单一映射，事件追踪记录光标矩形、组合范围和提交次数；探针失败即启用 Windows TSF 输入宿主。 | 全面铺开 UI 之前先行探针，真机选词并撤销，Step 7/8 在表格与 Word/幻灯片重复；普通/拼音输入 P95 ≤ 50 ms，后台导出时 ≤ 80 ms。 |
| GPU crate 依赖不同代 wgpu，集显、远程桌面或设备丢失导致白屏 | 配对锁版本，检查目标平台的 feature/重复依赖；以独立窗口样张验证离屏、颜色空间、剪裁和设备重建，软件重放兜底。 | 先行合成探针验证同帧显示，Step 6/7 确认硬件路径零常态回读，设备丢失后保留选区和未存编辑；4 核/8 GiB 集显实测滚动门槛。 |
| 中文字体替代、脚注、浮动、页域使 Word 与 PDF 页数或行断点不同 | 钉住字体版本、回退、页规格和视图；固定点分页、锚点比对、真实 Word/WPS 更新域；单列尚未覆盖的复杂对象。 | Step 4 核对原生对象，Step 5 核对页面和文字层，Step 8 核对同页预览、打印及原应用，禁止将对象存在当作分页已通过。 |
| 稀疏表因全列公式、打印或全轴样式意外物化，失效传播遗漏 | 段/区间表示、带修订缓存、按需绘制。记录实际轴段、非空格、瓦片、计算次数与进程峰值；随机小表全量计算作为对照。 | Step 3 全部基线数值用例逐项通过；Step 7 核对百万行边界及 2,000 个受影响公式呈现 P95 ≤ 250 ms。 |
| 模板或 XLSM 保存后丢失外部部件、宏、样式、批注或动画 | 普通编辑、受限原包补丁和模板替换分入口；比对部件摘要、关系、数字签名策略和再打开后的可编辑对象。 | Step 4/8 在原应用按同一路径完成连续编辑、保存、重开，透视再刷新，PPT 比对运动中点/终点；差异保留到报告。 |
| PDF 看起来正确但无法正确查找、批注或重排 | 除像素外验证文本、字形坐标、注释外观、页树和目标。用中西混排、扫描、透明叠印、旋转裁切样本；限解码资源，超预算走可取消任务。 | Step 5/6 分别用独立 PDF 阅读器检查显示、复制、高亮及中文便签，再核对原页/输出页顺序。 |
| 改掉旧大小限制后，迁移、保存或转换中断损伤原件 | 一致备份、暂存迁移、同卷写回、SHA-256、幂等意图、重启动作和 LF/CRLF 原字节核验。旧格式只在独立进程读取，转换完成及原件复核后发布。 | Step 2 故障注入涵盖满盘、进程终止、外部改写、保存中继续编辑、另存撞名及旧代理对；Step 5/8 跑 100 MiB TXT 和超 32/24 MiB 的文件/工作区。 |
| 绘图导出、字形、原应用测试或旧格式依赖实际上线才发现缺失 | 给原文件、生成方法、字体、各原应用版本和期望值建样本清单；完整离线包携带所需资源；在无开发工具机器测试安装版、便携版及旧格式转换。 | Step 8 校验 `cargo build --release` 产物、原生安装包、离线权限和运行时依赖，外部软件在专用核验机复开成品。 |

**性能计量。** 沿用 Windows 11 x64、4 核、8 GiB、集显、SSD、60 Hz、125% 缩放的基础机。冷/暖启动 P95 分别 ≤ 3 s/1.5 s，按键到正确字符实际呈现计时，滚动 P95 ≤ 20 ms、超过 33.3 ms 占比 ≤ 2%，典型 Office 写回含哈希及备份 ≤ 2 s，工作区事务 ≤ 1 s。空闲文件中心、典型单编辑器、五类并存分别 ≤ 350 MiB、650 MiB、1.2 GiB 私有字节。记录硬件、驱动、字体、快照及输入哈希，用 Windows 呈现追踪核对；启动 20 轮、打开/重算 30 轮、输入等 ≥ 200 次。超时计失败。同机回归超过 15% 时做交错复测。历史 Tauri/WebView2 或 Electron 数值只作参考；这些数字在文澜发布前均为目标。[基准协议与各模块预算](https://github.com/ZhaoZan010903/yanye-office/blob/18992374c93e112b5106a53002bc267c2ca5d338/docs/PERFORMANCE.md)

## 8. 确认点

### 后续实施与验收顺序

从 Step 5A 到 8B，每个停点记录工作区 `target/` 的实际字节数。独立冷编使用的临时 `CARGO_TARGET_DIR` 在留下命令和结果后立即清理。视觉回归只留压缩 PNG。开发构建对工作区保留行号表，外部依赖关闭调试信息。

| 步骤 | 本地交付与验收边界 |
| --- | --- |
| 3 | 稀疏轴、公式增量重算、透视与打印、多维表三视图查询、精确轴引用与存储回收闭环。 |
| 3.5 | 极简原生窗口先验证 iced_wgpu 0.14、vello_hybrid、vello_cpu 与 Parley 的依赖对齐、同帧合成、Corporate Clean 底色和微软拼音候选窗跟随；IME 探针失败即切换 Windows TSF。 |
| 4A / 4B | 先完成 OPC、XLSX/XLSM/CSV、只读 VBA 和原包补丁，再完成 DOCX/PPTX、批注修订、OMath、母版动画与保留版式替换。 |
| 5A / 5B / 5C | 依次完成 Hayro/lopdf 阅读批注与页面重组；流程图/BPMN、端口、正交绕障、泳道及 SVG/PNG/JSON/Mermaid；100 MiB TXT、Markdown/Mermaid、Word 分页、OMath 和 Krilla 流式 PDF 输出。 |
| 6 | 主壳（首页 / 文件 / 备份 / 设置 + 宣纸墨韵 Logo + 全家族 SVG 图标）及 Markdown（Typora 对齐）/ TXT / PDF（WPS PDF）完整界面。 |
| 7 / 7.6 | 统一 Ribbon 框架、整体动效系统、全场景 WPS 级鼠标右键菜单、快捷键调度；**Step 7.6 专项打磨**：Win11 原生圆角/阴影/外框、`WM_NCHITTEST` 八向缩放光标、高对比度层级令牌、WPS 级带图标多层级 Ribbon 排版，以及 `.doc` 等旧格式兼容嗅探与错误诊断修复。 |
| 8A / 8B | **Step 8A 迈向办公平替**：上线真实可编辑的电子表格（网格/公式栏/工作表栏）、Word 分页编辑器与含动画放映的 PPT 编辑器及 Windows XPS 物理打印；同步补强 `wenlan-calc` 常用 80+ 函数库与 `wenlan-doc`/`wenlan-ooxml` 富文本逐 Run 样式、合并单元格、列表编号与 PPT 主题色内核。**Step 8B**：独立验收 Word/WPS/Excel/PPT/Typora/Poppler 互操作、性能基准、Windows 安装包与便携离线 ZIP。 |
| 9（延后） | 上线独立频道「澜阁」（块式电子文档、多维表格三视图、文澜画板 ProcessOn 级矢量白板 UI，复用已封口的本地引擎）。 |

每个子步骤独立验收；原章节中的整步编号指其下全部子步骤。已冻结的技术栈、单机范围、视觉令牌和性能门槛继续适用。

已批准八个 crate 的责任划分、iced/Vello/Parley/Hayro 选型、稳定 ID 与单机事务协议，以及按原应用实际回读验收的办法。Step 1 的范围是 Cargo Workspace、领域类型、五类创作模型、六类文件元数据、序列化边界和校验测试。从首个存在 Cargo 清单的步骤起，每步运行 `cargo check` 与 `cargo test --workspace`，本步骤通过后再进入下一步。Step 0 没有原型或性能结果，框架真机集成和格式保真分别在对应步骤取证。
