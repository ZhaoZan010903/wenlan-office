# 文澜 WenLan Office

文澜是一套面向 Windows x64 的本地桌面办公套件。首页可新建、打开并编辑 Word、Excel、PowerPoint、PDF、Markdown 和 TXT 六类文件。桌面窗口由 Rust 原生绘制，支持微软拼音、GPU 加速及软件渲染。工作区与文件保存在本机。

## 现在可以做什么

| 文件 | 桌面端可用操作 |
| --- | --- |
| Word（DOCX） | 分页编辑文字、字符样式和表格，跨段落选区复制/剪切/粘贴与 200 页增量分页复用，管理批注及跟踪修订，接受或拒绝修改，编辑页眉页脚，导出 PDF 并调用 Windows 打印。 |
| Excel（XLSX / XLSM / CSV） | 百万行稀疏网格微秒级局部编辑（P95 0.149 ms）、二维行列区间依赖、动态数组溢出（`FILTER`/`UNIQUE`/`SORT`/`SORTBY`/`SEQUENCE`/`XLOOKUP`/`TEXTSPLIT`）、完整 OOXML 主题+tint 颜色/数字格式/1904 纪元与 209 个函数名（含别名），支持筛选、验证、条件格式、色阶、图表和透视表。XLSM 原包写回受保护区约束，VBA 仅供查看。 |
| PowerPoint（PPTX） | 完整 DrawingML 图形渲染管线（颜色变换/`clrMapOvr`/线性渐变/`blipFill` 图片填充/递归 `grpSp` 组合/虚线箭头连接线/`custGeom` 贝塞尔路径/30+ 预设几何/内嵌柱条折面饼图），WPS 20 种形状库浮层、70 色语义主题填充/轮廓/背景、舞台参考线与原生表格编辑、五套主题配色、页序备注动画及 F5 放映。 |
| PDF | 阅读、选取与检索文字，添加高亮、便签、下划线和删除线，旋转、重排、提取、合并页面，添加斜向水印或输出 AES-128 加密副本。签名文件按副本工作流处理。 |
| Markdown | 切换所见即所得与源码视图，编辑代码围栏、数学公式和 Mermaid 支持子集，导出 Word / PDF。 |
| TXT | 使用 Piece Table 编辑大文本、搜索替换、管理书签，保留支持的原始编码、BOM 和混合换行。 |

现代 Office 文件可直接打开。部分 RTF、HTML 和 ODF 等旧格式可走内置转换路径，其余依赖本机 LibreOffice。复杂对象及保护限制见[格式验收](docs/architecture/BASELINE-MATRIX.md)。块文档、多维表和白板已有独立内核，桌面「澜阁」仍在路线图上。

## Windows 便携版

在仓库根目录运行以下命令，将生成的 ZIP 解压到有写权限的目录，双击 `wenlan-app.exe`。需要软件渲染时使用同目录的 `wenlan-software.cmd`。包内的 `portable-data` 目录保存本地配置与工作区。

```powershell
cargo build --release --locked --offline -p wenlan-app
.\packaging\windows\build-portable.ps1 -Version 0.1.0 -SkipBuild
```

压缩包及 SHA-256 清单位于 `target/dist/`。仓库另附按用户安装的 [Inno Setup 脚本](packaging/windows/wenlan-office.iss)。最新 Wave 5 阶段一 WPS 级工作区与双后端门禁验收见 [Wave 5 阶段一门禁报告](docs/architecture/STEP-10-WAVE5-GATE1.md)，Wave 4 性能与 LibreOffice 三端视觉对照见 [Step 8C · Wave 4 验收](docs/architecture/STEP-9-WAVE4-ACCEPTANCE.md)（历史 Wave 3 真窗截图见 [Step 8B 验收](docs/architecture/STEP-8B-ACCEPTANCE.md)）。

---

## 视觉体系与设计规范（v3.2）

文澜桌面端提供明亮、墨夜、宣纸三套全局主题，143 枚 UI SVG 图标共用同一语义色映射。默认明亮主题采用 **StyleKit Corporate Clean** 语义色令牌（直接映射至 [`crates/wenlan-model/src/drawing.rs`](crates/wenlan-model/src/drawing.rs)）与 **「展卷清澜 · 宣纸墨韵」** 品牌及 10 枚国色折卷矢量图标体系：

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
    └── design/                 # v3.2 桌面设计规范、11 枚品牌 / 文件原稿、143 枚 UI 图标与概念图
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
| **Step 7 & 7.6** | 原生 Ribbon、文件交互、Win11 窗口与旧格式入口 | 已合入 | [桌面规范](docs/design/UI-DESIGN.md) |
| **Step 8A** | 六类新建入口、可编辑 Word / Excel / PPT、演示放映、PDF 缩略图和密码解锁 | Wave 2 已交付 | [Step 8A 验收](docs/architecture/STEP-8A-ACCEPTANCE.md) |
| **Step 8B** | 三主题、右键菜单、审阅与分析工具、真实窗口取证、性能与 Windows 分发 | Wave 3 已验收 | [Step 8B 验收](docs/architecture/STEP-8B-ACCEPTANCE.md) |
| **Step 8C** | 真实文档深水区：Excel 主题+tint/动态数组/二维索引、Word 跨段流式编辑/200 页增量分页、PPT DrawingML 全栈图形管线与 LibreOffice 三端视觉对照 | Wave 4 已验收 | [Wave 4 验收](docs/architecture/STEP-9-WAVE4-ACCEPTANCE.md) |
| **Wave 5 · 阶段一** | 对标 WPS 桌面工作区：跨画布 `Popover` + 70 色语义主题调色板、Excel「开始」聚光灯/格式刷/边框、Word「审阅」重构与窄窗溢出、PPT 20 种形状库与 70 色样式、GPU/软件双后端门禁实测 | 阶段一已验收（纯 Rust iced 路线确认） | [Wave 5 阶段一门禁](docs/architecture/STEP-10-WAVE5-GATE1.md) · [Wave 5 计划](docs/architecture/WAVE5-WPS-WORKSPACE-PLAN.md) |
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
- **阶段验收记录**：[Step 3](docs/architecture/STEP-3-ACCEPTANCE.md) · [Step 3.5](docs/architecture/STEP-3.5-ACCEPTANCE.md) · [Step 4A](docs/architecture/STEP-4A-ACCEPTANCE.md) · [Step 4B](docs/architecture/STEP-4B-ACCEPTANCE.md) · [Step 5A](docs/architecture/STEP-5A-ACCEPTANCE.md) · [Step 5B](docs/architecture/STEP-5B-ACCEPTANCE.md) · [Step 5C](docs/architecture/STEP-5C-ACCEPTANCE.md) · [Step 6](docs/architecture/STEP-6-ACCEPTANCE.md) · [Step 8A](docs/architecture/STEP-8A-ACCEPTANCE.md) · [Step 8B](docs/architecture/STEP-8B-ACCEPTANCE.md) · [Wave 4](docs/architecture/STEP-9-WAVE4-ACCEPTANCE.md)
