# 文澜 WenLan · 桌面界面设计规范（Figma · Corporate Clean）

本目录沉淀文澜原生桌面端（Step 6 – Step 8A）的 **Figma 设计源文件索引、语义变量规范与高分辨率界面设计稿**。所有画面严格遵循 [Step 0 架构冻结文档](../architecture/STEP-0.md) 中的 **StyleKit · Corporate Clean** 视觉基准，并与 [`crates/wenlan-model/src/drawing.rs`](../../crates/wenlan-model/src/drawing.rs) 中的 `ColorToken` 一一对应。

- **Figma 源文件（可编辑矢量、变量与组件实例）**：[WenLan Office — Corporate Clean Desktop UI](https://www.figma.com/design/tfnrghKTETC4A52HTZBaH8)
- **页面结构**：
  - Page 1 · `01 · Design System & Components`：[设计规范总览 (`node-id=2-62`)](https://www.figma.com/design/tfnrghKTETC4A52HTZBaH8?node-id=2-62)
  - Page 2 · `02 · Desktop Screens`：三套 `1440 × 900` 核心桌面视口（见下方节点直达链接）

---

## 1. 设计系统与语义令牌（Design System & Tokens）

![Corporate Clean 设计规范总览](images/00-design-system.png)

Figma 文件中建立了两组本地变量集合：`Corporate Clean / Colors`（23 项语义色变量，含显式 `scopes` 与 CSS `var(--wl-*)` 语法）与 `Corporate Clean / Metrics`（8 项间距与圆角变量），以及共享文字样式（`Noto Sans SC` + `JetBrains Mono`）、轻阴影样式（`Elevation/Card`、`Elevation/Window`）和可复用组件（`Button/Primary`、`Button/Secondary`、`StatusPill`、`WindowControls/Win11`）。

### 核心语义色与 `wenlan-model::drawing::ColorToken` 对照

| 视觉角色 | Figma Variable | `ColorToken` 枚举 | 色值 | 对比度与使用约束 |
| --- | --- | --- | --- | --- |
| 壳层 / 侧栏 / 工具栏 | `surface/app-shell` | `AppShell` / `Sidebar` / `Toolbar` | `#F8FAFC` | 全局浅冷灰底层，区分工作区与纸面 |
| 文档画布 / 卡片 / 弹层 | `surface/paper` | `Paper` / `Card` / `Popover` | `#FFFFFF` | 搭配 1 px `#E5E7EB` 边框与轻阴影 |
| 悬停底色 | `surface/hover` | `Hover` | `#F1F5F9` | 列表悬停、行号槽、次级开关底色 |
| 选中与活动行 | `surface/selected` | `Selected` | `#EFF6FF` | 树选中项、活动代码行、活动单元格 |
| 细分割线 / 卡片描边 | `border/default` | `Border` | `#E5E7EB` | 窗格分隔、网格线、卡片外框 |
| 输入框与强边界 | `border/strong` | `StrongBorder` / `InputBorder` | `#D1D5DB` | 搜索框、公式栏、代码块边框 |
| 主正文与标题 | `text/primary` | `Text` | `#0F172A` | 与 `#FFFFFF` 对比度 17.8∶1 |
| 悬停/选中底深灰小字 | `text/important` | `ImportantText` | `#475569` | 与 `#F1F5F9` / `#EFF6FF` 对比度 ≥ 6.9∶1 |
| 弱辅助信息 | `text/secondary` | `SecondaryText` | `#64748B` | 与 `#F8FAFC` 对比度 ≈ 4.55∶1（满足 WCAG AA） |
| 主按钮 / 激活 / 焦点环 | `brand/primary` | `Primary` / `Action` / `Focus` | `#1E40AF` | 主操作按钮、链接、键盘焦点指示 |
| 交互高亮 | `brand/interaction` | `Interaction` | `#3B82F6` | 激活边框、公式栏聚焦环 |
| 成功 / 警告 / 危险 | `status/{success,warning,danger}` | `Success` / `Warning` / `Danger` | `#10B981` / `#F59E0B` / `#DC2626` | 状态点须配文字标签，不单靠颜色传意 |
| 八大模块识别色 | `module/{word,excel,ppt,pdf,markdown,txt,whiteboard,base}` | `FileWord` … `WorkspaceBase` | `#185ABD` / `#107C41` / `#B7472A` / `#B42318` / `#6941C6` / `#475569` / `#0F766E` / `#7E3AA1` | 标签点、格式徽章、新建卡片与页签强调 |

> **铁律**：所有业务视图与 `DisplayList` 绘制原语均通过语义色引用解析颜色，严禁在 UI 视图中硬编码十六进制色值；文稿内作者自行指定的字体色/填充色则通过 `Paint::Authored` 独立保留。

---

## 2. 核心桌面界面设计稿（1440 × 900）

### 2.1 Typora 级 Markdown 与代码块工作台（Step 6 核心视图）

- **Figma 节点**：[01 · Markdown & Typora-Grade Code Workbench (`node-id=3-19`)](https://www.figma.com/design/tfnrghKTETC4A52HTZBaH8?node-id=3-19)

![Typora 级 Markdown 与代码块工作台](images/01-markdown-workbench.png)

- **顶部双层壳层**：Windows 11 原生标题栏与多标签栏（模块色圆点区分 `.md` / `.xlsx` / `.canvas` / `.pdf`），下方工具栏提供 `即时预览` / `源码 Ctrl+/` 切换、格式化与围栏插入、大纲/专注/打字机模式开关、`本地 WAL 已同步` 状态胶囊、`导出 PDF` 与 `保存 Ctrl+S`。
- **左侧双入口侧栏（248 px）**：支持在「文件中心」与「工作区树」之间快速切换，内置 `Ctrl+K` 检索框、项目页面树及实时文档大纲（高亮当前标题）。
- **中央即时预览纸面**：以原始 Markdown 为唯一权威源，呈现标题、元数据、外科手术式源码补丁说明引用块、可点击待办清单、**对标 Typora 的实用代码块**（语言下拉选择器、192 种离线语言、逐行状态缓存增量高亮、软换行感知逻辑行号、活动行淡蓝底色与光标、一键复制纯代码与折叠），以及共用 OpenType MATH 数学盒预览。
- **右侧检查器（268 px）与底栏（28 px）**：展示实时文档统计（中文字数、英文词数、代码行数、待办进度）、当前代码块配置与单键编辑 P95 遥测、引用/脚注反向索引，以及编码（`UTF-8 · CRLF`）、Windows TSF 微软拼音和缩放比例状态。

---

### 2.2 本地文件中心与工作区首页（File Center & Local Workspace Hub）

- **Figma 节点**：[02 · File Center & Local Workspace Hub (`node-id=4-32`)](https://www.figma.com/design/tfnrghKTETC4A52HTZBaH8?node-id=4-32)

![本地文件中心与工作区首页](images/02-file-center.png)

- **清晰区分两类对象**：明确区分「磁盘文件」（Ctrl+S 经 SHA-256 摘要校验、历史原件备份与原子写回确认）与「工作区文稿」（SQLite WAL 事务持久化的持续创作），并在状态列用 `已写回 · SHA-256 校验`、`仅工作区草稿`、`原包保护 · 宏只读禁运行`、`副本输出` 明确标识。
- **六大原生创作入口**：顶部快速新建条覆盖 Word（DOCX）、Excel（XLSX）、PPT（PPTX）、Markdown、流程图白板与多维表格，全部由本地 Rust 内核驱动。
- **离线可信保障**：左侧导航内置「已授权本地目录」清单、「原件备份与恢复（`file-backups`）」入口及「100% 本地离线运行」状态卡片，底部汇总四大 Rust 引擎状态。

---

### 2.3 稀疏电子表格与 Office Ribbon 视口（Sparse Spreadsheet & Office Ribbon）

- **Figma 节点**：[03 · Sparse Spreadsheet & Office Ribbon (`node-id=5-43`)](https://www.figma.com/design/tfnrghKTETC4A52HTZBaH8?node-id=5-43)

![稀疏电子表格与 Office Ribbon 视口](images/03-spreadsheet-ribbon.png)

- **Corporate Clean 功能区（Ribbon）**：遵循 `OFFICE_RIBBON.md` 交互约定，提供 `文件` 绿底入口及 `开始 / 插入 / 页面布局 / 公式 / 数据 / 透视分析 / 视图` 分组标签，支持 `F10` 全键盘导航与 `Ctrl+F1` 折叠功能区。
- **公式栏与冻结稀疏网格**：公式栏带 `#3B82F6` 聚焦环，网格支持 `A1:XFD1048576` 稀疏寻址、活动单元格 `#EFF6FF` 底色 + 2 px `#1E40AF` 边框，下方面板展示可在 Excel / WPS 再编辑的嵌入式原生柱状图与稀疏轴/范围订阅证明卡片。
- **右侧透视与重算检查器（276 px）**：集成切片器筛选标签（华东 / 华南 / 华北）、`wenlan-calc` 增量重算遥测（受影响公式数、耗时、112 项 Excel/WPS 语义一致状态）及工作区跨文稿反向引用（采购评审 P1 场景）。

---

## 3. 快捷键与无障碍实现契约（Step 6 – 8A 落地参考）

| 快捷键 | 作用域 | 预期行为 |
| --- | --- | --- |
| `Ctrl+S` / `Ctrl+Shift+S` | 全局 | 磁盘标签执行摘要校验+原件备份+同卷写回 / 另存为 |
| `Ctrl+K` | 全局 | 打开本地全文检索（FTS5 trigram + 中文短词倒排） |
| `Ctrl+/` | Markdown | 即时预览 ↔ 源码视图无缝切换，保持精确光标与统一撤销栈 |
| `F10` / `Ctrl+F1` | Office Ribbon | 进入 Ribbon 键盘焦点导航（方向键/Home/End/Esc） / 折叠展开功能区 |
| `F2` | 电子表格 | 进入当前活动单元格内联中文 TSF 编辑 |
| `F5` / `Shift+F5` | PPT 演示 | 从头 / 从当前页启动本地全屏逐段动画放映 |
