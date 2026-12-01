<p align="center">
  <img src="docs/design/icons/wenlan-logo.svg" width="96" height="96" alt="文澜 WenLan Office" />
</p>

<h1 align="center">🌊 文澜 · WenLan Office</h1>

<p align="center">
  <strong>纯 Rust 搓出来的 Windows 本地办公套件 🦀 没广告、没会员、不套壳、断网照样用 ✨</strong>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-Edition%202024-000000?logo=rust&logoColor=white" alt="Rust Edition 2024" />
  <img src="https://img.shields.io/badge/Render-iced%200.14%20%2B%20wgpu%20%2B%20Vello-1E40AF" alt="iced 0.14 + wgpu + Vello" />
  <img src="https://img.shields.io/badge/OS-Windows%20x64-0F766E?logo=windows&logoColor=white" alt="Windows x64" />
  <img src="https://img.shields.io/badge/unsafe__code-forbid-1E6146" alt="unsafe_code = forbid" />
  <img src="https://img.shields.io/badge/Tests-614%20Passed-16A34A" alt="614 Passed" />
  <img src="https://img.shields.io/badge/Offline-100%25%20Local-B54A2E" alt="100% Local" />
</p>

<p align="center">
  <a href="#why">🤔 为什么写它</a> ·
  <a href="#screenshots">📸 真窗截图</a> ·
  <a href="#features">🧰 能干啥</a> ·
  <a href="#benchmarks">⚡ 跑分实测</a> ·
  <a href="#quickstart">🚀 怎么跑起来</a> ·
  <a href="PLAN.md">🗺️ 进度与计划 (PLAN.md)</a>
</p>

<p align="center">
  <img src="docs/design/icons/wenlan-word.svg" width="32" alt="Word" />
  &nbsp;
  <img src="docs/design/icons/wenlan-excel.svg" width="32" alt="Excel" />
  &nbsp;
  <img src="docs/design/icons/wenlan-xlsm.svg" width="32" alt="XLSM" />
  &nbsp;
  <img src="docs/design/icons/wenlan-ppt.svg" width="32" alt="PowerPoint" />
  &nbsp;
  <img src="docs/design/icons/wenlan-pdf.svg" width="32" alt="PDF" />
  &nbsp;
  <img src="docs/design/icons/wenlan-markdown.svg" width="32" alt="Markdown" />
  &nbsp;
  <img src="docs/design/icons/wenlan-txt.svg" width="32" alt="TXT" />
</p>

<br />

<p align="center">
  <img src="docs/design/screenshots/excel-charts-sparklines.png" width="94%" alt="文澜表格实窗截图：7 标签工作区、单元格迷你图与画布悬浮矢量图表" />
</p>

---

<a id="why"></a>

## 🤔 为什么自己搓一个？

实在受够了现在的办公软件：

- 😤 打开个 20 KB 的表格要先看 3 秒开屏广告，顺手弹个「开通超级会员解锁导出」
- 🐘 套个浏览器内核（Electron / WebView2）随便开两份文档内存就奔 1 GB 去了，微软拼音候选框还动不动乱飞
- ☁️ 动不动逼你登录、强制同步云盘，本地改个表格还要担心格式被洗烂

所以干脆从零用 **纯 Rust** 写一套自己天天用的本地办公软件：

- 🚫 **彻底清净**：没广告、没会员、没登录墙、没后台上传，拔掉网线也能 100% 正常干活
- 🦀 **真原生渲染**：`iced 0.14` + `wgpu` + `Vello` + `Parley` + Win32 原生 TSF 输入法；有显卡走 GPU 贴着 60Hz 丝滑滚动，老机子/虚拟机加个 `--software` 就能退回 **~50 MB** 内存的软件渲染
- 🧩 **不毁原文件**：改一个单元格或一段文字走原包差分补丁，尽量保住原文件里的主题色、透视表、宏和复杂排版；底层用 SQLite WAL 防崩，断电也不怕白干
- 🎨 **顺手又耐看**：工作区密度对齐大家最习惯的 WPS 布局（7 标签、70 色色板、聚光灯、护眼模式），自带 **明亮 / 墨夜 / 宣纸** 三套主题和 161 枚手绘线性图标

---

<a id="screenshots"></a>

## 📸 真窗截图

> 全是 Windows 真机窗口直截，没 P 图 👇

<table>
  <tr>
    <td width="50%">
      <img src="docs/design/screenshots/excel-70color-popover.png" alt="Excel 70 色主题调色板浮层" />
      <p align="center"><sub>🎨 <strong>Excel「开始」</strong>：跨网格 70 色主题色板 + Hex 输入 + 方向键选色</sub></p>
    </td>
    <td width="50%">
      <img src="docs/design/screenshots/excel-xuan-eyecare.png" alt="Excel 宣纸护眼模式与分页预览" />
      <p align="center"><sub>🍵 <strong>Excel「视图」</strong>：一键宣纸护眼、分页虚线水印、自动筛选与单元格批注</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="docs/design/screenshots/word-wps-home.png" alt="Word 开始标签与样式卡" />
      <p align="center"><sub>📝 <strong>Word「开始」</strong>：内联样式卡片、大纲导航、标尺和 200 页增量分页</sub></p>
    </td>
    <td width="50%">
      <img src="docs/design/screenshots/ppt-vector-chart.png" alt="PowerPoint 原生矢量图表" />
      <p align="center"><sub>🎞️ <strong>PPT「插入」</strong>：原生 DrawingML 矢量图表、20 种形状库与演讲者备注</sub></p>
    </td>
  </tr>
</table>

---

<a id="features"></a>

## 🧰 六个常用工具，一个软件全搞定

| 工具 | 格式 | 已经能用的功能 |
| :--- | :---: | :--- |
| 📊 **表格** | `.xlsx` `.xlsm` `.csv` | 百万行稀疏网格 · **209 个公式函数** + 动态数组溢出（`XLOOKUP` / `FILTER` / `UNIQUE` / `SORT` / `TEXTSPLIT`）· 7 标签高密度 Ribbon · 70 色主题色写回 · 画布可拖拽/缩放矢量图表 & 迷你图 · 列头多选筛选 / 分列 / 去重 / 批注 / 保护 / 聚光灯 🔦 |
| 📝 **文字** | `.docx` | 200 页长文档增量分页复用 · 内联样式卡 + 格式刷 + 70 色字色/底纹 · 行距/边距/纸型/分栏写回 · 跨段选区 · 批注正文双向定位 + 跟踪修订 · 窄窗自动收折溢出菜单 · 导出可搜索 PDF & 直接打印 🖨️ |
| 🎞️ **演示** | `.pptx` | 完整 DrawingML 图形渲染（渐变、图片填充、嵌套组合、箭头连接线、自定义路径、30+ 预设几何）· 20 种形状库 & 柱/折/饼图原生插入 · 5 套主题一键换色 · 参考线、置顶/置底与 F5 激光笔放映 🔴 |
| 📑 **PDF** | `.pdf` | `Hayro` 瓦片流畅阅读 · 旋转/裁剪页也能精准选字搜索 · 高亮 / 中文便签 / 下划线 · 旋转、拖拽重排、拆分合并 · 加斜向水印 & AES-128 加密副本 🔒 |
| ✍️ **Markdown** | `.md` | 所见即所得 + 源码秒切 · 代码块高亮 · 数学公式 & Mermaid 图表 · 一键导 Word / PDF 📤 |
| 📄 **大文本** | `.txt` | Piece Table 引擎，100 MB 大日志秒开编辑不卡死 · 书签、正则替换 · 保留原编码、BOM 和换行符 🧷 |

> 💡 **小提示**：`.doc` / `.xls` / `.ppt` / `.rtf` / `.odt` / `.ods` / `.odp` 这些老格式支持内置读取或自动找本机 LibreOffice 转换。  
> 🚧 **正在路上**：仓库里其实已经写好了 **块文档、多维表格三视图、流程图白板** 三个独立内核，后面 **Step 9「澜阁」** 会把它们搬上桌面端！

---

<a id="benchmarks"></a>

## ⚡ 跑分实测（真机数据，不吹牛）

都在普通轻薄本（i7-1165G7 / Iris Xe / 1080p 60Hz）上实测跑出来的：

| 测试项 | 实测数字 | 详细报告 |
| :--- | :--- | :--- |
| ⚡ **10 万稀疏格局部写入** | P50 **`0.021 ms`** · P95 **`0.149 ms`** | [Wave 4 报告](docs/architecture/STEP-9-WAVE4-ACCEPTANCE.md) |
| 🧮 **2,000 宽区间公式重算** | P50 **`0.0033 ms`** · P95 **`0.0048 ms`** | [Wave 4 报告](docs/architecture/STEP-9-WAVE4-ACCEPTANCE.md) |
| 📖 **200 页 Word 改最后一段重排** | **`0.394 ms`**（只重排 1 页、复用 199 页，快了 ~81 倍） | [Wave 4 报告](docs/architecture/STEP-9-WAVE4-ACCEPTANCE.md) |
| 🎞️ **GPU 60Hz 表格连续滚动** | P50 **`16.61 ms`** · P95 **`18.98 ms`**（CPU 仅 **`3.18 ms/帧`**） | [Wave 5 门禁](docs/architecture/STEP-10-WAVE5-GATE1.md) |
| 🪶 **`--software` 软件渲染内存** | 整棵进程树私有工作集 **`~51.7 MB`** | [Wave 5 门禁](docs/architecture/STEP-10-WAVE5-GATE1.md) |
| 🛡️ **代码质量与测试** | 全局 **`unsafe_code = "forbid"`** · **`614` 个测试全过 · 0 警告** | [Step 11 验收](docs/architecture/STEP-11-WAVE56-ACCEPTANCE.md) |

---

## 🏗️ 仓库里都有啥

8 个拆得清清楚楚的 Rust Crate（详细目录树和模块说明见 [`PLAN.md`](PLAN.md)）：

```text
wenlan-model    📦 纯 std 零依赖基础模型、强类型 ID、DisplayList 与语义色令牌
wenlan-storage  🗄️ SQLite WAL 事务、FTS5 全文检索、原子保存防丢稿、旧格式转换
wenlan-calc     📊 百万行稀疏 AVL 网格、209 函数引擎、动态数组、透视表与多维表内核
wenlan-ooxml    🧩 流式 OPC、DOCX / XLSX / XLSM / PPTX 读写与原包差分补丁
wenlan-pdf      📑 Hayro 瓦片渲染、中文批注写回与 lopdf 页面重组
wenlan-canvas   🖍️ R 树、正交避障连线、BPMN 泳道与 Mermaid 画板内核
wenlan-doc      ✍️ 百兆 TXT Piece Table、Markdown / Word 增量分页与 PDF 导出
wenlan-app      🖥️ iced 0.14 + wgpu + Vello 桌面壳、WPS 控件库与原生微软拼音 TSF
```

---

<a id="quickstart"></a>

## 🚀 怎么跑起来？

需要 **Windows 10 / 11 x64** 和 **Rust（Edition 2024，见 [`rust-toolchain.toml`](rust-toolchain.toml)）**：

```powershell
# 1. 拉代码
git clone https://github.com/ZhaoZan010903/wenlan-office.git
cd wenlan-office

# 2. 跑一遍全量离线测试（614 passed）
cargo test --workspace -j 2 --locked --offline

# 3. 编译 Release 桌面端
cargo build --release --locked --offline -p wenlan-app

# 4. 打一个绿色便携版 ZIP（输出到 target/dist/）
.\packaging\windows\build-portable.ps1 -Version 0.1.0 -SkipBuild
```

解压便携包后：
- 🖱️ 双击 `wenlan-app.exe` → 默认 GPU 硬件加速
- 💻 双击 `wenlan-software.cmd` → 纯软件渲染（虚拟机 / 核显老机子救星）
- 📁 所有配置和工作区都放在旁边的 `portable-data/` 里，拷进 U 盘带走就行

---

## 🗺️ 进度、路线图和更多文档

想知道每个阶段做到了哪、后面还打算加什么功能、或者翻看每次和 LibreOffice 的视觉对照记录：

- 📋 **项目状态 & 开发计划**：[`PLAN.md`](PLAN.md)
- 🎨 **桌面设计规范 & 161 枚 SVG 图标**：[`docs/design/UI-DESIGN.md`](docs/design/UI-DESIGN.md) · [`docs/design/icons/`](docs/design/icons/)
- 📐 **架构与格式支持基线**：[`docs/architecture/STEP-0.md`](docs/architecture/STEP-0.md) · [`docs/architecture/BASELINE-MATRIX.md`](docs/architecture/BASELINE-MATRIX.md)
- 🧪 **实测验收归档**：[Wave 4 视觉对照](docs/architecture/STEP-9-WAVE4-ACCEPTANCE.md) · [Wave 5 门禁实测](docs/architecture/STEP-10-WAVE5-GATE1.md) · [Wave 5.2 + Wave 6 验收](docs/architecture/STEP-11-WAVE56-ACCEPTANCE.md)

<br />

<p align="center">
  <sub>🌊 <strong>文澜 WenLan Office</strong> · Made with 🦀 Rust & ☕ — 安安静静写好每一份文档。</sub>
</p>
