# 文澜办公 · 项目状态、技术架构与开发计划（PLAN）

> 本文件由原 `README.md` 迁移并持续维护，用于记录 **文澜 WenLan Office** 的工程架构、能力基线、各波次开发进度与独立验收档案。项目介绍与视觉预览请回到 [`README.md`](README.md)。

---

## 一、当前能力基线（截至 `Step 11 · Wave 5.2 + Wave 6`）

| 文件 | 桌面端已落地能力 |
| --- | --- |
| **Word（DOCX）** | WPS 高密度「开始 / 插入 / 页面布局 / 视图 / 审阅」全标签，内联样式卡片（正文 / 标题 1–3 / 引用）、格式刷、70 色字色与底纹/高亮、行距与页边距/纸张/分栏节属性持久化、跨段落流式选区与 200 页增量分页复用（`0.394 ms`）、批注与正文双向联动定位、跟踪修订与窄窗键盘溢出菜单、页眉页脚、PDF 导出及 Windows 打印。 |
| **Excel（XLSX / XLSM / CSV）** | WPS 7 大核心标签（`开始 / 插入 / 页面 / 公式 / 数据 / 审阅 / 视图`）与窄窗自动溢出；百万行稀疏网格微秒级局部编辑（P95 `0.149 ms`）、二维行列区间依赖、动态数组溢出（`FILTER` / `UNIQUE` / `SORT` / `SORTBY` / `SEQUENCE` / `XLOOKUP` / `TEXTSPLIT`）、209 个函数名（含 7 大分类 52 函数模板下拉）与名称管理器；70 色 OOXML 主题+tint 颜色与 5 套工作簿主题实时联动、12 套单元格样式、格式刷、聚光灯高亮行列、护眼暖纸与分页预览；画布内可拖拽/缩放原生矢量图表（`xl/charts/` + `xl/drawings/`）与 `x14` 单元格迷你图；列头多选搜索筛选、多条件排序、去重、分列、数据有效性、单元格批注与工作表保护。XLSM 原包写回受保护区约束，VBA 仅供查看。 |
| **PowerPoint（PPTX）** | 完整 DrawingML 图形渲染管线（颜色变换/`clrMapOvr`/线性渐变/`blipFill` 图片填充/递归 `grpSp` 组合/虚线箭头连接线/`custGeom` 贝塞尔路径/30+ 预设几何/内嵌柱条折面饼图）；WPS 20 种形状库浮层、原生柱/折/饼图插入、70 色语义主题填充/轮廓/背景、五套企业主题色板联动、对象对齐与置顶/置底层级、舞台三分线参考线、原生表格编辑、页序备注动画及 F5 激光笔放映。 |
| **PDF** | 阅读、选取与检索文字，添加高亮、便签、下划线和删除线，旋转、重排、提取、合并页面，添加斜向水印或输出 AES-128 加密副本。签名文件按副本工作流处理。 |
| **Markdown** | 切换所见即所得与源码视图，编辑代码围栏、数学公式和 Mermaid 支持子集，导出 Word / PDF。 |
| **TXT** | 使用 Piece Table 编辑 100 MiB 级大文本、搜索替换、管理书签，保留支持的原始编码、BOM 和混合换行。 |

现代 Office 文件可直接打开。部分 RTF、HTML 和 ODF 等旧格式可走内置转换路径，其余依赖本机 LibreOffice。复杂对象及保护限制见 [格式基线矩阵](docs/architecture/BASELINE-MATRIX.md)。块文档、多维表和白板已有独立内核，桌面「澜阁」位于下一阶段（Step 9）路线图上。

---

## 二、开发路线与里程碑验收状态

项目按独立可验收里程碑推进，每阶段均执行离线编译、全量单元测试、实物互验与磁盘纪律检查：

| 里程碑 | 核心交付 | 当前状态 | 验收归档 |
| --- | --- | --- | --- |
| **Step 0 & 1** | 架构冻结、数据协议、基线矩阵与纯 `std` `wenlan-model` | 已完成并推送 | [STEP-0.md](docs/architecture/STEP-0.md) · [LOCAL-DATA.md](docs/architecture/LOCAL-DATA.md) · [BASELINE-MATRIX.md](docs/architecture/BASELINE-MATRIX.md) |
| **Step 2** | `wenlan-storage`（SQLite WAL、迁移、FTS5/短词索引、原子写回、旧格式沙箱转换） | 已完成并推送 | 七格式 LibreOffice 实跑往返通过 |
| **Step 3** | `wenlan-calc`（百万行稀疏 AVL 轴、基线公式、区间依赖、多级透视、多维表三视图） | 已完成并推送 | [STEP-3-ACCEPTANCE.md](docs/architecture/STEP-3-ACCEPTANCE.md) |
| **Step 3.5** | `wenlan-app` 原生渲染与输入法探针（`iced_wgpu` + `vello_hybrid` 同帧合成、Windows TSF 微软拼音） | 已完成并推送 | [STEP-3.5-ACCEPTANCE.md](docs/architecture/STEP-3.5-ACCEPTANCE.md) |
| **Step 4A** | `wenlan-ooxml` 表格篇（流式 OPC、XLSX/XLSM/CSV、透视切片器图表、只读 VBA、112 例 `COUNTIF` 对齐） | 已完成并推送 | [STEP-4A-ACCEPTANCE.md](docs/architecture/STEP-4A-ACCEPTANCE.md) |
| **Step 4B** | `wenlan-ooxml` Word/PPT 篇（DOCX/PPTX 双向读写、批注修订、OMath、母版动画、邮件合并、保留版式替换） | 已完成并推送 | [STEP-4B-ACCEPTANCE.md](docs/architecture/STEP-4B-ACCEPTANCE.md) |
| **Step 5A** | `wenlan-pdf`（Hayro 渲染、旋转/CropBox/UserUnit 坐标、高亮/中文便签、页面重组、Poppler + pypdf 回读） | 已完成并推送 | [STEP-5A-ACCEPTANCE.md](docs/architecture/STEP-5A-ACCEPTANCE.md) |
| **Step 5B** | `wenlan-canvas`（R 树检索、正交避障路由、BPMN/泳道、Mermaid、SVG/PNG/JSON；千节点拖动 P95 ≈ 1.05–1.55 ms） | 已完成并推送 | [STEP-5B-ACCEPTANCE.md](docs/architecture/STEP-5B-ACCEPTANCE.md) |
| **Step 5C** | `wenlan-doc`（100 MiB TXT Piece Table、Typora 级 Markdown/代码块、共享数学盒、Word 分页与双路 PDF） | 已完成并推送 | [STEP-5C-ACCEPTANCE.md](docs/architecture/STEP-5C-ACCEPTANCE.md) |
| **Step 6** | `wenlan-app` 桌面首发（主壳、文件中心、宣纸墨韵 Logo + SVG 图标、Markdown / TXT / PDF 编辑器与 TSF 真窗验收） | 已完成并推送 | [STEP-6-ACCEPTANCE.md](docs/architecture/STEP-6-ACCEPTANCE.md) |
| **Step 7 & 7.6** | 原生 Ribbon、文件交互、Win11 窗口与旧格式入口 | 已合入 | [桌面规范](docs/design/UI-DESIGN.md) |
| **Step 8A** | 六类新建入口、可编辑 Word / Excel / PPT、演示放映、PDF 缩略图和密码解锁 | Wave 2 已交付 | [Step 8A 验收](docs/architecture/STEP-8A-ACCEPTANCE.md) |
| **Step 8B** | 三主题、右键菜单、审阅与分析工具、真实窗口取证、性能与 Windows 分发 | Wave 3 已验收并推送 | [Step 8B 验收](docs/architecture/STEP-8B-ACCEPTANCE.md) |
| **Step 8C** | 真实文档深水区：Excel 主题+tint/动态数组/二维索引、Word 跨段流式编辑/200 页增量分页、PPT DrawingML 全栈图形管线与 LibreOffice 三端视觉对照 | Wave 4 已验收并推送 | [Wave 4 验收](docs/architecture/STEP-9-WAVE4-ACCEPTANCE.md) |
| **Step 10 (Wave 5 · 阶段一)** | 跨画布 `Popover` + 70 色语义主题调色板、Excel「开始」聚光灯/格式刷/边框、Word「审阅」重构与窄窗溢出、PPT 20 种形状库、GPU/软件双后端门禁实测（纯 Rust iced 路线确认） | 已验收并推送 | [Wave 5 阶段一门禁](docs/architecture/STEP-10-WAVE5-GATE1.md) · [Wave 5 计划](docs/architecture/WAVE5-WPS-WORKSPACE-PLAN.md) |
| **Step 11 (Wave 5.2 + Wave 6)** | 161 枚 UI 图标 + `ui::wps_menus` 套件、Excel 7 标签全量 WPS 工作区 + 画布悬浮矢量图表/迷你图/列头多选筛选/分列去重/批注保护/主题切换、Word 开始与节版式重构、PPT 原生矢量图表插入/对齐/层级（**614 通过 / 0 失败**） | W56-A/B 已落地并推送；W56-C 联合巡检与便携重包待触发 | [Step 11 验收](docs/architecture/STEP-11-WAVE56-ACCEPTANCE.md) |
| **Step 9（下一大阶段）** | 独立频道「澜阁」（块式电子文档、多维表格三视图与 ProcessOn 级文澜画板 UI，直接复用 `wenlan-doc` / `wenlan-calc` / `wenlan-canvas` 既有内核） | 待规划启动 | — |

---

## 三、技术架构与 Workspace 结构

```text
wenlan-office/
├── Cargo.toml                  # Workspace 清单、统一 Edition 2024 与 unsafe_code = "forbid"
├── Cargo.lock                  # 离线可复现依赖锁文件
├── vendor/iced_wgpu/           # iced_wgpu 0.14 单行补丁（max_bind_groups: 4 以适配 Vello）
├── packaging/windows/          # 便携版打包脚本（build-portable.ps1）与 Inno Setup 安装脚本
├── crates/
│   ├── wenlan-model/           # 纯 std 零依赖领域模型：128 位强类型 ID、五类模型、DisplayList 与语义色令牌
│   ├── wenlan-storage/         # SQLite WAL 事务、幂等重试、FTS5 + 短词索引、原子写回备份、旧格式沙箱转换
│   ├── wenlan-calc/            # 稀疏 AVL 轴树、209 函数 AST 公式、动态数组、区间增量重算、多级透视与多维表三视图
│   ├── wenlan-ooxml/           # 流式 OPC、DOCX/XLSX/XLSM/PPTX 双向读写、图表/迷你图/批注/主题与原包差分补丁
│   ├── wenlan-pdf/             # Hayro 0.9 有界瓦片渲染、旋转/CropBox 坐标逆算、批注写回与 lopdf 页面重组
│   ├── wenlan-canvas/          # R 树检索、正交避障路由、BPMN/泳道事务编辑、Mermaid 解析与 SVG/PNG/JSON 交换
│   ├── wenlan-doc/             # 100 MiB TXT Piece Table、Typora 级 Markdown/代码块、Word 增量分页、OMath 与双路 PDF
│   └── wenlan-app/             # iced 0.14 + wgpu 27 + vello_hybrid/vello_cpu 桌面壳、WPS 级浮层控件与 Win32 TSF
└── docs/
    ├── architecture/           # 架构冻结方案、数据协议、基线矩阵、互验脚本与各阶段独立验收报告
    └── design/                 # v3.2 桌面设计规范、11 枚品牌 / 文件原稿、161 枚 UI 图标、实窗截图与早期概念图
```

### 核心原生技术栈

- **原生窗口与二维渲染**：`iced 0.14` + `wgpu 27` + `vello_hybrid` / `vello_cpu 0.0.5`（GPU 硬件零常态读回合成，设备丢失双次自动回退软件渲染）
- **文字排版与中文输入**：`Parley / Fontique 0.7` + Windows 原生 TSF `ITextStoreACP` 单一宿主（100%–200% 多档缩放精准定位微软拼音候选框）
- **PDF 阅读与导出**：`Hayro 0.9` + `lopdf 0.47`（外源 PDF 阅读/批注/重组）+ `Krilla` / 磁盘暂存流式写出（可搜索大 PDF 输出）
- **本地存储与安全边界**：`rusqlite`（bundled SQLite WAL）、工作区全局 `unsafe_code = "forbid"`（仅 `wenlan-storage` 与 `wenlan-app` 极窄 Win32 FFI 显式豁免并附安全证明）、`wenlan-model` 严守零外部依赖

---

## 四、视觉体系与设计资产（v3.2）

文澜桌面端提供**明亮、墨夜、宣纸**三套全局主题，**161 枚 UI SVG 图标**共用同一语义色映射。默认明亮主题采用 **StyleKit Corporate Clean** 语义色令牌（直接映射至 [`crates/wenlan-model/src/drawing.rs`](crates/wenlan-model/src/drawing.rs)）与 **「展卷清澜 · 宣纸墨韵」** 品牌及 10 枚国色折卷矢量图标体系：

- **完整桌面设计规范（v3.2）**：[`docs/design/UI-DESIGN.md`](docs/design/UI-DESIGN.md)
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

## 五、本地离线构建、门禁校验与便携打包

### 环境要求
- **操作系统**：Windows 10 / 11 x64
- **Rust 工具链**：见 [`rust-toolchain.toml`](rust-toolchain.toml)（Rust Edition 2024）
- **可选外部转换器**：若需转换 `.doc` / `.xls` / `.ppt` / `.rtf` / `.odt` / `.ods` / `.odp` 旧格式，可安装本机 LibreOffice（支持自动探测）

### 四道离线工程门禁与便携打包命令

```powershell
# 1. 代码格式检查
cargo fmt --all --check

# 2. 全工作区零警告编译检查
cargo check --workspace --all-targets --locked --offline

# 3. 全工作区离线单测与集成测试（614 passed / 0 failed）
cargo test --workspace -j 2 --locked --offline

# 4. 构建 Release 桌面程序并打包 Windows 便携版 ZIP（输出至 target/dist/）
cargo build --release --locked --offline -p wenlan-app
.\packaging\windows\build-portable.ps1 -Version 0.1.0 -SkipBuild
```

压缩包及 SHA-256 清单位于 `target/dist/`。解压到有写权限的目录后双击 `wenlan-app.exe` 即可运行，无独显或需软件渲染时使用同目录 `wenlan-software.cmd`。包内 `portable-data` 目录保存本地配置与工作区。仓库另附按用户安装的 [Inno Setup 脚本](packaging/windows/wenlan-office.iss)。

---

## 六、架构与验收文档索引

- **总架构与技术选型**：[`docs/architecture/STEP-0.md`](docs/architecture/STEP-0.md)
- **本地存储、事务与迁移协议**：[`docs/architecture/LOCAL-DATA.md`](docs/architecture/LOCAL-DATA.md)
- **功能基线与夹具矩阵**：[`docs/architecture/BASELINE-MATRIX.md`](docs/architecture/BASELINE-MATRIX.md)
- **WPS 对标工作区路线**：[`docs/architecture/WAVE5-WPS-WORKSPACE-PLAN.md`](docs/architecture/WAVE5-WPS-WORKSPACE-PLAN.md)
- **阶段验收记录**：[Step 3](docs/architecture/STEP-3-ACCEPTANCE.md) · [Step 3.5](docs/architecture/STEP-3.5-ACCEPTANCE.md) · [Step 4A](docs/architecture/STEP-4A-ACCEPTANCE.md) · [Step 4B](docs/architecture/STEP-4B-ACCEPTANCE.md) · [Step 5A](docs/architecture/STEP-5A-ACCEPTANCE.md) · [Step 5B](docs/architecture/STEP-5B-ACCEPTANCE.md) · [Step 5C](docs/architecture/STEP-5C-ACCEPTANCE.md) · [Step 6](docs/architecture/STEP-6-ACCEPTANCE.md) · [Step 8A](docs/architecture/STEP-8A-ACCEPTANCE.md) · [Step 8B](docs/architecture/STEP-8B-ACCEPTANCE.md) · [Wave 4](docs/architecture/STEP-9-WAVE4-ACCEPTANCE.md) · [Wave 5 阶段一](docs/architecture/STEP-10-WAVE5-GATE1.md) · [Wave 5.2 + Wave 6](docs/architecture/STEP-11-WAVE56-ACCEPTANCE.md)
