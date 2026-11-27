# 文澜 WenLan Office

**纯 Rust 原生本地桌面办公套件** — 不依赖 Node.js、Chromium、WebView2 或本机 Microsoft Office，面向 Windows x64 打造的离线文档、表格、演示、PDF、Markdown 与流程图白板一体化工作台。

> **设计哲学**：100% 本地优先（零云端依赖、零遥测）· 统一 `DisplayList` 渲染协议（屏幕、打印、PDF 同源）· **StyleKit Corporate Clean** 清晰克制的专业界面 · 原生 Office 格式双向无损互操作。

---

## 界面设计预览（Figma · Corporate Clean）

文澜桌面端采用统一语义色令牌（直接映射到 [`crates/wenlan-model/src/drawing.rs`](crates/wenlan-model/src/drawing.rs)，全链路满足 WCAG AA ≥ 4.5∶1 文字对比度）。完整可编辑矢量、变量集合与组件库见：

- **Figma 设计源文件**：[WenLan Office — Corporate Clean Desktop UI](https://www.figma.com/design/tfnrghKTETC4A52HTZBaH8)
- **界面规范与令牌映射文档**：[`docs/design/UI-DESIGN.md`](docs/design/UI-DESIGN.md)

### 1. Typora 级 Markdown 与代码块工作台
![Typora 级 Markdown 与代码块工作台](docs/design/images/01-markdown-workbench.png)

### 2. 本地文件中心与工作区首页
![本地文件中心与工作区首页](docs/design/images/02-file-center.png)

### 3. 稀疏电子表格与 Office Ribbon
![稀疏电子表格与 Office Ribbon](docs/design/images/03-spreadsheet-ribbon.png)

<details>
<summary>展开查看 Corporate Clean 设计系统与语义色令牌总览</summary>

![Corporate Clean 设计规范总览](docs/design/images/00-design-system.png)

</details>

---

## 核心能力矩阵

### 六类本地磁盘文件

| 格式类别 | 原生能力与关键特性 |
| --- | --- |
| **Word（`.docx`）** | 原生 OOXML 流式读写、样式/分节/不等宽分栏/页眉页脚继承、浮动框与 OMath 公式、署名批注与修订跟踪、目录与跨段 `REF`、邮件合并、同结构比较稿与保留版式替换 |
| **Excel（`.xlsx` / `.xlsm` / `.csv`）** | `A1:XFD1048576` 稀疏 AVL 轴树、15 项基线公式与区间依赖增量重算、多级透视表与切片器、原生图表、XLSM 禁宏原包保护与只读 VBA 源码展示、Excel/WPS 实测语义对齐 |
| **PowerPoint（`.pptx`）** | 16∶9 与自定义页幅、母版→版式→页继承、单词级富文本、形状/图层、切入/淡化过渡、段落播放与贝塞尔自定义运动路径 |
| **PDF（`.pdf`）** | `Hayro 0.9` 有界离屏瓦片渲染与真实文字层提取（支持旋转、非零 `CropBox`、`UserUnit`）、全文检索、高亮与中文便签批注、`lopdf` 页面重排/提取/合并与签名保护 |
| **Markdown（`.md`）** | 源码唯一权威 + 外科手术式最小补丁（无损保留 CRLF、YAML Frontmatter、未知围栏）、Typora 级即时预览、192 种离线语言与逐行增量高亮代码块、共用数学盒与 Mermaid/flow/sequence 矢量图 |
| **TXT（`.txt`）** | 面向 100 MiB 大文件的 Piece Table 引擎，支持 UTF-8 / UTF-16LE/BE / GBK / GB18030（含四字节映射与无损原字节写回）、混合行尾撤销恢复、跨块搜索与书签 |

> 七种旧格式（`.doc` / `.rtf` / `.odt` / `.xls` / `.ods` / `.ppt` / `.odp`）通过独立配置、禁宏、可取消且带 Windows Job Object 进程回收的本地 LibreOffice 子进程完成转换，并保留原件核验。

### 五类离线工作区创作应用

- **电子文档**：基于稳定 `BlockId` 的块式文档、子页树、任务清单、本地附件与全文检索（FTS5 trigram + 中文短词倒排）。
- **电子表格**：与磁盘 XLSX 共享同一套 `wenlan-calc` 稀疏存储、公式增量重算与打印分页内核。
- **多维表格（Base）**：9 种字段类型（含多选标签、同表关联、计算公式），表格 / 看板 / 月历三视图共享同一 `RecordId` 与实时投影。
- **演示稿**：从大纲生成独立页与备注，编辑面、全屏放映与 PDF 导出共用一套几何模型。
- **流程图与矢量白板**：6 种基础形状 + 数据库 + BPMN 图元、水平/垂直泳道、自定义端口吸附、R 树空间查询、正交避障路由（预览/定稿双预算）、自由笔迹与 SVG / PNG / JSON / Mermaid 四格式交换。

---

## 技术架构与 Workspace 结构

```text
wenlan-office/
├── Cargo.toml                  # Workspace 清单、统一 Edition 2024 与 unsafe_code = "forbid"
├── Cargo.lock                  # 离线可复现依赖锁文件
├── vendor/iced_wgpu/           # iced_wgpu 0.14 单行补丁（max_bind_groups: 4 以适配 Vello）
├── crates/
│   ├── wenlan-model/           # 纯 std 零依赖领域模型：128 位强类型 ID、五类模型、DisplayList 与 Corporate Clean 令牌
│   ├── wenlan-storage/         # SQLite WAL 事务、幂等重试、FTS5 + 短词索引、原子写回备份、LibreOffice 沙箱转换
│   ├── wenlan-calc/            # 稀疏 AVL 轴树、AST 公式与区间增量重算、多级透视、打印分页与多维表三视图
│   ├── wenlan-ooxml/           # 流式 OPC、DOCX/XLSX/XLSM/PPTX 读写、只读 VBA、邮件合并、比较稿与原包补丁
│   ├── wenlan-pdf/             # Hayro 0.9 有界瓦片渲染、旋转/CropBox 坐标逆算、批注写回与 lopdf 页面重组
│   ├── wenlan-canvas/          # R 树检索、正交避障路由、BPMN/泳道事务编辑、Mermaid 解析与 SVG/PNG/JSON 交换
│   ├── wenlan-doc/             # 100 MiB TXT Piece Table、Typora 级 Markdown/代码块、Word 分页、OMath 与双路 PDF
│   └── wenlan-app/             # iced 0.14 + wgpu 27 + vello_hybrid/vello_cpu 桌面壳、Windows TSF 微软拼音与物理打印
└── docs/
    ├── architecture/           # 架构冻结方案、数据协议、基线矩阵与各阶段独立验收报告
    └── design/                 # Figma 设计规范文档与导出设计稿 PNG
```

### 核心原生技术栈

- **原生窗口与二维渲染**：`iced 0.14` + `wgpu 27` + `vello_hybrid` / `vello_cpu 0.0.5`（GPU 硬件零常态读回合成，设备丢失双次自动回退软件渲染）
- **文字排版与中文输入**：`Parley / Fontique 0.7` + Windows 原生 TSF `ITextStoreACP` 单一宿主（100%–200% 多档缩放精准定位微软拼音候选框）
- **PDF 阅读与导出**：`Hayro 0.9` + `lopdf 0.47`（外源 PDF 阅读/批注/重组）+ `Krilla` / 磁盘暂存流式写出（可搜索大 PDF 输出）
- **本地存储与安全边界**：`rusqlite`（bundled SQLite WAL）、工作区全局 `unsafe_code = "forbid"`（仅 `wenlan-storage` 与 `wenlan-app` 极窄 Win32 FFI 显式豁免并附安全证明）、`wenlan-model` 严守零外部依赖

---

## 开发路线与验收进度

项目按 14 个独立可验收里程碑推进，每个阶段均执行离线编译、全量单元测试、实物互验与磁盘纪律检查：

| 里程碑 | 核心交付 | 当前状态 | 验收归档 |
| --- | --- | --- | --- |
| **Step 0 & 1** | 架构冻结、数据协议、基线矩阵与纯 `std` `wenlan-model` | 已完成并推送 | [STEP-0.md](docs/architecture/STEP-0.md) · [LOCAL-DATA.md](docs/architecture/LOCAL-DATA.md) · [BASELINE-MATRIX.md](docs/architecture/BASELINE-MATRIX.md) |
| **Step 2** | `wenlan-storage`（SQLite WAL、迁移、FTS5/短词索引、原子写回、LibreOffice 七格式沙箱） | 已完成并推送 | 含七格式 LibreOffice 26.8 实跑往返通过 |
| **Step 3** | `wenlan-calc`（百万行稀疏 AVL 轴、15 基线公式、区间依赖、透视 `62→76→78→140`、多维表三视图） | 已完成并推送 | [STEP-3-ACCEPTANCE.md](docs/architecture/STEP-3-ACCEPTANCE.md) |
| **Step 3.5** | `wenlan-app` 原生渲染与输入法探针（`iced_wgpu` + `vello_hybrid` 同帧合成、双次设备丢失恢复、Windows TSF 微软拼音） | 已完成并推送 | [STEP-3.5-ACCEPTANCE.md](docs/architecture/STEP-3.5-ACCEPTANCE.md) |
| **Step 4A** | `wenlan-ooxml` 表格篇（流式 OPC、40,002 格 XLSX、Excel/WPS 透视切片器图表互验、`macro01.xlsm` VBA、112 例 `COUNTIF` 实测语义） | 已完成并推送 | [STEP-4A-ACCEPTANCE.md](docs/architecture/STEP-4A-ACCEPTANCE.md) |
| **Step 4B** | `wenlan-ooxml` Word/PPT 篇（DOCX/PPTX 双向读写、批注修订、OMath、母版动画、邮件合并、比较稿与三格式保留版式替换） | 已完成并推送 | [STEP-4B-ACCEPTANCE.md](docs/architecture/STEP-4B-ACCEPTANCE.md) |
| **Step 5A** | `wenlan-pdf`（Hayro 有界渲染、旋转/CropBox/UserUnit 精确坐标、高亮/中文便签、页面重组、Poppler + pypdf 独立回读） | 已完成并推送 | [STEP-5A-ACCEPTANCE.md](docs/architecture/STEP-5A-ACCEPTANCE.md) |
| **Step 5B** | `wenlan-canvas`（R 树检索、正交避障路由、BPMN/泳道事务、Mermaid 围栏、SVG/PNG/JSON 导出；1,000 节点 / 1,500 边拖动 P95 ≈ 1.05–1.55 ms） | 已完成并推送 | [STEP-5B-ACCEPTANCE.md](docs/architecture/STEP-5B-ACCEPTANCE.md) |
| **Step 5C** | `wenlan-doc`（100 MiB TXT Piece Table、Typora 级 Markdown/代码块、共享数学盒、Word 分页器与双路可搜索 PDF） | 已完成并推送 | [STEP-5C-ACCEPTANCE.md](docs/architecture/STEP-5C-ACCEPTANCE.md) |
| **Step 6** | `wenlan-app` 桌面首发（主壳、文件中心、工作区树、多标签与 PDF / Markdown / TXT 完整交互编辑器） | 已推送阶段快照，待完成验收 | [交接记录](docs/architecture/STEP-6-ACCEPTANCE.md) |
| **Step 7** | `wenlan-app` 数据工作台（百万行电子表格、多维表格三视图与块式电子文档 UI） | 待开始 | — |
| **Step 8A** | `wenlan-app` 专业版面与打印（Word 分页 UI、PPT 动画放映、流程图白板 UI 与 Windows XPS 物理打印） | 待开始 | — |
| **Step 8B** | 全套 6 软件互操作总验（Word / WPS / Excel / PPT / Typora / Poppler）、基础机性能基准与 Windows 安装包 / 便携离线 ZIP | 待开始 | — |

> 截至 Step 5C，工作区离线自动化测试 **376 通过 / 0 失败**（另有 11 项需本机前台或外部办公软件环境的 `#[ignore]` 专项校样）。

---

## 本地构建与测试

### 环境要求
- **操作系统**：Windows 10 / 11 x64
- **Rust 工具链**：见 [`rust-toolchain.toml`](rust-toolchain.toml)（Rust Edition 2024）
- **可选外部转换器**：若需测试 `.doc`/`.xls`/`.ppt`/`.rtf`/`.odt`/`.ods`/`.odp` 旧格式转换，安装本地 LibreOffice 即可自动发现

### 常用离线校验命令

```powershell
# 代码格式检查
cargo fmt --all --check

# 全工作区零警告编译检查
cargo check --workspace --all-targets --locked --offline

# 运行全工作区离线单元测试与集成测试
cargo test --workspace --locked --offline

# 构建 Release 桌面探针 / 应用
cargo build --release --locked --offline -p wenlan-app
```

---

## 架构与验收文档索引

- **总架构与技术选型**：[`docs/architecture/STEP-0.md`](docs/architecture/STEP-0.md)
- **本地存储、事务与迁移协议**：[`docs/architecture/LOCAL-DATA.md`](docs/architecture/LOCAL-DATA.md)
- **功能基线与夹具矩阵**：[`docs/architecture/BASELINE-MATRIX.md`](docs/architecture/BASELINE-MATRIX.md)
- **Figma 界面规范与设计稿**：[`docs/design/UI-DESIGN.md`](docs/design/UI-DESIGN.md)
- **阶段验收记录**：[Step 3](docs/architecture/STEP-3-ACCEPTANCE.md) · [Step 3.5](docs/architecture/STEP-3.5-ACCEPTANCE.md) · [Step 4A](docs/architecture/STEP-4A-ACCEPTANCE.md) · [Step 4B](docs/architecture/STEP-4B-ACCEPTANCE.md) · [Step 5A](docs/architecture/STEP-5A-ACCEPTANCE.md) · [Step 5B](docs/architecture/STEP-5B-ACCEPTANCE.md)
