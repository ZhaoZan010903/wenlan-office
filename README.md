# 文澜 WenLan Office

**纯 Rust 原生本地桌面办公套件** — 不依赖 Node.js、Chromium、WebView2 或本机 Microsoft Office，面向 Windows x64 打造的离线文档、表格、演示、PDF、Markdown 与大文本一体化工作台。

> **设计哲学**：100% 本地优先（零云端依赖、零遥测）· 统一 `DisplayList` 渲染协议（屏幕、打印、PDF 同源）· **StyleKit Corporate Clean + 宣纸墨韵** 现代 Win11 桌面界面 · 原生 Office 格式双向无损互操作。

---

## 当前真实进度与能力边界（实机状态透明说明）

本项目按严格离线门禁推进，桌面端代码与底层内核处于持续迭代中。以下按**实际可交互状态**如实区分：

| 类别 | 当前桌面端状态 | 已就位内核与当前交互能力 | 后续冲刺方向 |
| --- | --- | --- | --- |
| **Markdown (`.md`)** | **可完整编辑** | 源码唯一权威 + 外科手术式最小补丁、Typora 级即时预览/源码切换（`Ctrl+/`）、专注/打字机模式、192 种离线代码高亮、数学公式、Mermaid 矢量图、4 套主题与导出 PDF/Word | Step 7.6 图标化 Ribbon 排版优化、高频代码语言置顶、富导出补全 |
| **TXT (`.txt`)** | **可完整编辑** | 面向 100 MiB 大文件的 Piece Table 引擎、UTF-8 / UTF-16 / GBK / GB18030 无损写回、混合换行恢复、跨块正则搜索与行书签 | Step 7.6 图标化 Ribbon 升级 |
| **PDF (`.pdf`)** | **可阅读、批注与重组** | `Hayro 0.9` 离屏瓦片渲染与文字层提取（支持旋转、`CropBox`、`UserUnit`）、全文检索、高亮与中文便签、`lopdf` 页面旋转/提取/合并/删除与签名保护 | 全页按需缩略图、密码解锁、更多批注类型 |
| **Word (`.docx`)** | **当前仅只读预览与导出 PDF** | `wenlan-ooxml` 双向读写、批注修订、OMath、邮件合并、比较稿与保留版式替换内核已就位；桌面端目前为静态分页只读预览 | **Step 8A 全面接入可编辑 Word 编辑器**，并补强段落内逐 Run 富文本样式、合并单元格与列表编号分页 |
| **Excel (`.xlsx` / `.xlsm` / `.csv`)** | **当前仅只读预览与导出 PDF** | `wenlan-calc` 百万行稀疏 AVL 轴树、15 项基线公式增量重算、多级透视、只读 VBA 与原包补丁内核已就位；桌面端目前为静态分页只读预览 | **Step 8A 全面接入交互式电子表格网格、公式栏与工作表栏**，并将公式函数库从 15 项扩充至日常高频 80+ 函数 |
| **PowerPoint (`.pptx`)** | **当前仅只读预览与导出 PDF** | `wenlan-ooxml` 母版→版式→页继承、形状图层、过渡与贝塞尔运动路径内核已就位；桌面端目前为静态只读预览 | **Step 8A 全面接入幻灯片舞台、缩略图胶片、备注与全屏放映**，补齐主题色与图表/表格渲染 |
| **旧格式（`.doc` / `.xls` / `.ppt` / `.rtf` / `.odt` / `.ods` / `.odp`）** | **需本机 LibreOffice 转换** | 独立配置、禁宏、Windows Job Object 进程回收的沙箱转换框架已实现，但未装 LibreOffice 时无法打开，且对常见伪 `.doc`（RTF/HTML 改后缀）存在误拒 | **Step 7.6** 放宽格式嗅探、回传完整错误诊断并支持取消；后续补齐纯 Rust RTF/ODF 兜底解析与“另存为现代格式” |
| **澜阁（块文档 / 多维表 / 画板）** | **内核已验 · UI 延后至 Step 9** | `wenlan-storage` / `wenlan-calc` / `wenlan-canvas`（R 树、正交绕障、BPMN、泳道）均已通过离线验收，Phase 1 聚焦纯文件办公平替，界面暂不暴露空壳 | Step 9 上线独立「澜阁」频道 |

> 截至 Step 6 封口验收，工作区离线自动化测试 **425 通过 / 0 失败**（另有 12 项需交互桌面或外部办公软件的 `#[ignore]` 专项校样），Release 首页启动外部 P95 ≈ **0.88–0.90 s**，空闲私有内存 ≈ **273 MiB**。详见证据报告 [`docs/architecture/STEP-6-ACCEPTANCE.md`](docs/architecture/STEP-6-ACCEPTANCE.md)。

---

## 视觉体系与设计规范（v3.2）

文澜桌面端采用 **StyleKit Corporate Clean** 语义色令牌（直接映射至 [`crates/wenlan-model/src/drawing.rs`](crates/wenlan-model/src/drawing.rs)）与 **「展卷清澜 · 宣纸墨韵」** 品牌及 10 枚国色折卷矢量图标体系：

- **最新完整桌面设计规范（v3.2）**：[`docs/design/UI-DESIGN.md`](docs/design/UI-DESIGN.md)（含 Win11 原生圆角/阴影/八向缩放光标、高对比度层级令牌、WPS 级带图标多层级 Ribbon 排版与右键菜单规范）
- **品牌主 Logo 与全家族 SVG 矢量源文件**：[`docs/design/icons/`](docs/design/icons/)
- **早期 Figma 视觉探索稿**：[WenLan Office — Corporate Clean Desktop UI](https://www.figma.com/design/tfnrghKTETC4A52HTZBaH8)

<details>
<summary>展开查看早期 Corporate Clean 界面概念图与设计令牌总览</summary>

### 1. Markdown 与代码块工作台
![Markdown 与代码块工作台](docs/design/images/01-markdown-workbench.png)

### 2. 本地文件中心与工作区首页
![本地文件中心与工作区首页](docs/design/images/02-file-center.png)

### 3. 稀疏电子表格与 Office Ribbon
![稀疏电子表格与 Office Ribbon](docs/design/images/03-spreadsheet-ribbon.png)

### 4. Corporate Clean 设计系统总览
![Corporate Clean 设计规范总览](docs/design/images/00-design-system.png)

</details>

---

## 技术架构与 Workspace 结构

```text
wenlan-office/
├── Cargo.toml                  # Workspace 清单、统一 Edition 2024 与 unsafe_code = "forbid"
├── Cargo.lock                  # 离线可复现依赖锁文件
├── vendor/iced_wgpu/           # iced_wgpu 0.14 单行补丁（max_bind_groups: 4 以适配 Vello）
├── crates/
│   ├── wenlan-model/           # 纯 std 零依赖领域模型：128 位强类型 ID、五类模型、DisplayList 与语义色令牌
│   ├── wenlan-storage/         # SQLite WAL 事务、幂等重试、FTS5 + 短词索引、原子写回备份、旧格式沙箱转换
│   ├── wenlan-calc/            # 稀疏 AVL 轴树、AST 公式与区间增量重算、多级透视、打印分页与多维表三视图
│   ├── wenlan-ooxml/           # 流式 OPC、DOCX/XLSX/XLSM/PPTX 读写、只读 VBA、邮件合并、比较稿与原包补丁
│   ├── wenlan-pdf/             # Hayro 0.9 有界瓦片渲染、旋转/CropBox 坐标逆算、批注写回与 lopdf 页面重组
│   ├── wenlan-canvas/          # R 树检索、正交避障路由、BPMN/泳道事务编辑、Mermaid 解析与 SVG/PNG/JSON 交换
│   ├── wenlan-doc/             # 100 MiB TXT Piece Table、Typora 级 Markdown/代码块、Word 分页、OMath 与双路 PDF
│   └── wenlan-app/             # iced 0.14 + wgpu 27 + vello_hybrid/vello_cpu 桌面壳、Windows TSF 微软拼音与打印
└── docs/
    ├── architecture/           # 架构冻结方案、数据协议、基线矩阵与各阶段独立验收报告
    └── design/                 # v3.2 桌面设计规范、11 枚 SVG 矢量图标原稿与概念图
```

### 核心原生技术栈

- **原生窗口与二维渲染**：`iced 0.14` + `wgpu 27` + `vello_hybrid` / `vello_cpu 0.0.5`（GPU 硬件零常态读回合成，设备丢失双次自动回退软件渲染）
- **文字排版与中文输入**：`Parley / Fontique 0.7` + Windows 原生 TSF `ITextStoreACP` 单一宿主（100%–200% 多档缩放精准定位微软拼音候选框）
- **PDF 阅读与导出**：`Hayro 0.9` + `lopdf 0.47`（外源 PDF 阅读/批注/重组）+ `Krilla` / 磁盘暂存流式写出（可搜索大 PDF 输出）
- **本地存储与安全边界**：`rusqlite`（bundled SQLite WAL）、工作区全局 `unsafe_code = "forbid"`（仅 `wenlan-storage` 与 `wenlan-app` 极窄 Win32 FFI 显式豁免并附安全证明）、`wenlan-model` 严守零外部依赖

---

## 开发路线与验收进度

项目按独立可验收里程碑推进，每阶段均执行离线编译、全量单元测试、实物互验与磁盘纪律检查：

| 里程碑 | 核心交付 | 当前状态 | 验收归档 |
| --- | --- | --- | --- |
| **Step 0 & 1** | 架构冻结、数据协议、基线矩阵与纯 `std` `wenlan-model` | 已完成并推送 | [STEP-0.md](docs/architecture/STEP-0.md) · [LOCAL-DATA.md](docs/architecture/LOCAL-DATA.md) · [BASELINE-MATRIX.md](docs/architecture/BASELINE-MATRIX.md) |
| **Step 2** | `wenlan-storage`（SQLite WAL、迁移、FTS5/短词索引、原子写回、旧格式沙箱转换） | 已完成并推送 | 七格式 LibreOffice 实跑往返通过 |
| **Step 3** | `wenlan-calc`（百万行稀疏 AVL 轴、15 基线公式、区间依赖、多级透视、多维表三视图） | 已完成并推送 | [STEP-3-ACCEPTANCE.md](docs/architecture/STEP-3-ACCEPTANCE.md) |
| **Step 3.5** | `wenlan-app` 原生渲染与输入法探针（`iced_wgpu` + `vello_hybrid` 同帧合成、Windows TSF 微软拼音） | 已完成并推送 | [STEP-3.5-ACCEPTANCE.md](docs/architecture/STEP-3.5-ACCEPTANCE.md) |
| **Step 4A** | `wenlan-ooxml` 表格篇（流式 OPC、XLSX/XLSM/CSV、透视切片器图表、只读 VBA、112 例 `COUNTIF` 对齐） | 已完成并推送 | [STEP-4A-ACCEPTANCE.md](docs/architecture/STEP-4A-ACCEPTANCE.md) |
| **Step 4B** | `wenlan-ooxml` Word/PPT 篇（DOCX/PPTX 双向读写、批注修订、OMath、母版动画、邮件合并、保留版式替换） | 已完成并推送 | [STEP-4B-ACCEPTANCE.md](docs/architecture/STEP-4B-ACCEPTANCE.md) |
| **Step 5A** | `wenlan-pdf`（Hayro 渲染、旋转/CropBox/UserUnit 坐标、高亮/中文便签、页面重组、Poppler + pypdf 回读） | 已完成并推送 | [STEP-5A-ACCEPTANCE.md](docs/architecture/STEP-5A-ACCEPTANCE.md) |
| **Step 5B** | `wenlan-canvas`（R 树检索、正交避障路由、BPMN/泳道、Mermaid、SVG/PNG/JSON；千节点拖动 P95 ≈ 1.05–1.55 ms） | 已完成并推送 | [STEP-5B-ACCEPTANCE.md](docs/architecture/STEP-5B-ACCEPTANCE.md) |
| **Step 5C** | `wenlan-doc`（100 MiB TXT Piece Table、Typora 级 Markdown/代码块、共享数学盒、Word 分页与双路 PDF） | 已完成并推送 | [STEP-5C-ACCEPTANCE.md](docs/architecture/STEP-5C-ACCEPTANCE.md) |
| **Step 6** | `wenlan-app` 桌面首发（主壳、文件中心、宣纸墨韵 Logo + SVG 图标、Markdown / TXT / PDF 编辑器与 TSF 真窗验收） | 已完成并推送 | [STEP-6-ACCEPTANCE.md](docs/architecture/STEP-6-ACCEPTANCE.md) |
| **Step 7 & 7.6** | 统一 Ribbon、全链路动效、WPS 级右键菜单与快捷键；**现代 Win11 圆角/阴影/八向缩放光标、高对比度层级、图标化多行 Ribbon 与 `.doc` 旧格式修复** | 本地打磨中 | 依 [UI-DESIGN.md](docs/design/UI-DESIGN.md) v3.2 收口 |
| **Step 8A** | **迈向真平替**：Word / Excel / PPT 真实可编辑桌面套件（网格/公式栏/分页编辑/幻灯片舞台）、`wenlan-calc` 80+ 常用函数与 `wenlan-doc`/`ooxml` 富文本表格主题内核补强、Windows XPS 物理打印 | 即将启动 | — |
| **Step 8B** | 全套 6 软件互操作总验（Word / WPS / Excel / PPT / Typora / Poppler）、基础机性能基准与 Windows 安装包 / 便携离线 ZIP | 规划中 | — |
| **Step 9** | 独立频道「澜阁」（块式电子文档、多维表格三视图与 ProcessOn 级文澜画板 UI，复用既有内核） | 延后规划 | — |

---

## 本地构建与测试

### 环境要求
- **操作系统**：Windows 10 / 11 x64
- **Rust 工具链**：见 [`rust-toolchain.toml`](rust-toolchain.toml)（Rust Edition 2024）
- **可选外部转换器**：若需转换 `.doc` / `.xls` / `.ppt` / `.rtf` / `.odt` / `.ods` / `.odp` 旧格式，可安装本机 LibreOffice（支持自动探测）

### 常用离线校验命令

```powershell
# 代码格式检查
cargo fmt --all --check

# 全工作区零警告编译检查
cargo check --workspace --all-targets --locked --offline

# 运行全工作区离线单元测试与集成测试
cargo test --workspace --locked --offline

# 构建 Release 桌面程序
cargo build --release --locked --offline -p wenlan-app
```

---

## 架构与设计文档索引

- **总架构与技术选型**：[`docs/architecture/STEP-0.md`](docs/architecture/STEP-0.md)
- **本地存储、事务与迁移协议**：[`docs/architecture/LOCAL-DATA.md`](docs/architecture/LOCAL-DATA.md)
- **功能基线与夹具矩阵**：[`docs/architecture/BASELINE-MATRIX.md`](docs/architecture/BASELINE-MATRIX.md)
- **v3.2 桌面设计规范与矢量图标**：[`docs/design/UI-DESIGN.md`](docs/design/UI-DESIGN.md) · [`docs/design/icons/`](docs/design/icons/)
- **阶段验收记录**：[Step 3](docs/architecture/STEP-3-ACCEPTANCE.md) · [Step 3.5](docs/architecture/STEP-3.5-ACCEPTANCE.md) · [Step 4A](docs/architecture/STEP-4A-ACCEPTANCE.md) · [Step 4B](docs/architecture/STEP-4B-ACCEPTANCE.md) · [Step 5A](docs/architecture/STEP-5A-ACCEPTANCE.md) · [Step 5B](docs/architecture/STEP-5B-ACCEPTANCE.md) · [Step 5C](docs/architecture/STEP-5C-ACCEPTANCE.md) · [Step 6](docs/architecture/STEP-6-ACCEPTANCE.md)
