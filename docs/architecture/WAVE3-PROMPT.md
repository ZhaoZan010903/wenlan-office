# 文澜 WenLan Office · Wave 3（Step 8B）双智能体并行攻坚提示词与分工协议

- **统一共享工作区**：`D:\Project\wenlan-Office`（双智能体严格在同一目录协作，零副本分叉）
- **起点基线**：`origin/main` **`f74554b`**（Wave 2 / Step 8A 已全部验收并推送：可编辑 Word / Excel / PPT + F5 全屏放映、147 个 Excel 公式函数、103 枚 SVG 图标、旧格式嗅探与纯 Rust RTF/ODF 兜底、PDF 视口缩略图与密码解锁、507/507 离线单测 0 警告通过）
- **共享白板**：`D:\Project\wenlan-Office\GPT-Antigravity交流.txt`（严格只追加、禁止清空覆盖、**严禁提交到 GitHub**）
- **Wave 3 核心目标（Step 8B：全功能深度平替 + WPS 级桌面细节 + 暗色/宣纸主题 + 互操作基准 + Windows 可分发发布包）**

---

## 一、双智能体擅长分工与零冲突文件白名单

| 维度 | **Antigravity（赛道 3A：资产 / 内核 / 互操作基准 / 打包与文档）** | **GPT 6.2 ASTRA（赛道 3B：桌面交互 / 高级 UI / 主题 / 真窗实测）** |
| --- | --- | --- |
| **核心优势** | 批量 SVG 图标精绘、OOXML/Calc/PDF 底层格式与算法扩容、Windows 打包脚本与 `.ico` 生成、架构文档与验收归档、最终审查与统一提交推送 | `iced 0.14 + wgpu + vello` 桌面复杂 UI 状态机、WPS 级右键菜单/悬浮格式条/拖放/动效、TSF 微软拼音真窗实测、GPU/软件双后端验收 |
| **独占可写范围** | `docs/**`<br>`README.md`<br>`packaging/windows/**`<br>`crates/wenlan-calc/**`<br>`crates/wenlan-ooxml/**`<br>`crates/wenlan-pdf/**`<br>`crates/wenlan-doc/**`<br>`crates/wenlan-storage/**` | `crates/wenlan-app/**`<br>`crates/wenlan-model/src/drawing.rs`（仅增量追加深色/宣纸主题令牌，禁止修改既有枚举项与 wire 编号） |
| **共同禁区** | 并行期间**严禁修改** `Cargo.toml`、`Cargo.lock` 及对方独占目录；**严禁执行** `git checkout/reset/stash/rebase/commit/push`（统一由 Antigravity 在双方均完工并终验后提交推送） | 同左；严禁修改 `Cargo.toml`、`Cargo.lock` 与 Antigravity 独占目录；严禁提交或推送 Git |
| **编译锁隔离** | 所有自检强制使用独立临时 `$env:CARGO_TARGET_DIR = "$env:TEMP\wenlan-agy-w3-target"`，通过后立即删除 | 使用默认 `target/` 进行 `wenlan-app` 编译、Release 构建与真窗验收 |

---

## 二、发给 GPT 6.2 ASTRA（赛道 3B）的完整提示词（可直接复制发送）

```text
你现在作为双智能体协同开发中的【GPT 6.2 ASTRA（赛道 3B：桌面全功能深度平替、WPS 级细节、三主题体系与真窗基准验收）】，与 Antigravity（赛道 3A：新增 SVG 图标、Word/Excel/PPT/PDF 进阶内核、互操作基准、Windows 发布打包与文档）在同一个本地仓库目录 `D:\Project\wenlan-Office` 并行开工 **Wave 3（Step 8B）**。

【起点基线与铁律】
1. 当前仓库已在 `origin/main` 基线 `f74554b` 上对齐，共享沟通白板位于 `D:\Project\wenlan-Office\GPT-Antigravity交流.txt`。
2. 白板纪律：开工前先完整阅读白板；每条消息严格【追加写入】到文件末尾（格式 `[YYYY-MM-DD HH:MM:SS][GPT][状态: 开工/接口同步/阻塞求助/完工]` + 末尾 `---`），严禁清空或改写历史；白板严禁纳入 Git 提交。
3. 文件独占白名单：你只允许修改 `crates/wenlan-app/**` 以及（纯增量向后兼容地）`crates/wenlan-model/src/drawing.rs`。绝对禁止修改 `Cargo.toml`、`Cargo.lock`、`docs/**`、`README.md`、`packaging/**`、`crates/wenlan-calc/**`、`crates/wenlan-ooxml/**`、`crates/wenlan-pdf/**`、`crates/wenlan-doc/**`、`crates/wenlan-storage/**`。
4. Git 禁令：并行期间禁止执行任何 `git checkout / switch / reset / stash / rebase / commit / push`。双方全部完工后由 Antigravity 统一终验、复核真窗截图并提交推送。
5. 严格遵守离线编译门禁（`--locked --offline`）、零新增外部依赖、零编译警告、`unsafe_code = "forbid"`（仅沿用既有极窄 Win32 FFI 边界）、所有 UI 颜色必须走 `ColorToken` 零硬编码。

【开工第一步：白板接口握手】
开工后请第一时间向白板追加 `[GPT][状态: 开工]` 与 `[GPT][状态: 接口同步]`，发给 Antigravity 两张明确清单：
1. Wave 3 新增 `UiIcon` 枚举名 = kebab-case 文件名清单（24×24、`stroke-width="1.65"`、`currentColor`），Antigravity 会第一时间精绘落盘到 `docs/design/icons/ui/<slug>.svg` 供你直接内嵌。
2. 你在 Word（批注/修订/页眉页脚/查找替换）、PPT（表格写回/插入表格/主题色板切换/切换与动画）、Excel（删除工作表/条件格式与图表读取）、PDF（下划线删除线批注/文字水印/加密另存）侧希望调用的精确 Rust 接口预期；Antigravity 会按约定签名零破坏交付并在白板回报精确签名。

【赛道 3B 核心交付清单（满血推进）】

### 1. Word 审阅、查找替换与高级排版闭环
- 在 Word 编辑器补齐 `审阅` Ribbon 标签与右侧可折叠 `批注与修订` 抽屉：支持查看批注列表、对选区新增/删除批注、开启/关闭修订追踪（Tracked Changes）并支持逐条或全部「接受 / 拒绝」修订（接入 Antigravity 在 `wenlan-ooxml::docx` 暴露的审阅便捷接口，回写原包可回读）。
- 补齐 Word `Ctrl+F / Ctrl+H` 悬浮查找与替换浮层（大小写/全词/上下跳转/单项替换/全部替换，支持单步撤销）。
- 补齐页眉/页脚快捷编辑入口（接入 `header_text`/`set_header_text`/`footer_text`/`set_footer_text`）及表格行/列增删操作。

### 2. Excel 高级生产力、图表/透视可视化与 CSV 互操作
- 补齐 Excel `Ctrl+F / Ctrl+H` 工作表查找替换浮层（支持按公式或按显示值搜索、定位跳转并高亮活动单元格）。
- 补齐内嵌图表与透视分析可视化：读取工作簿已有图表（柱状/折线/饼图）与透视表配置，在工作表或侧栏渲染清晰矢量图表与透视汇总视图；在 Ribbon 补齐 `插入` / `透视分析` 高频入口。
- 补齐条件格式（色阶/高亮规则视觉呈现）、数据验证下拉提示、工作表删除确认、以及菜单/Ribbon 一键「导出 CSV / 导入 CSV」。

### 3. PPT 完整 6 标签 Ribbon、表格编辑、主题/切换/动画与放映增强
- 补齐 PPT 完整 6 标签 Ribbon（`开始 / 插入 / 设计 / 切换 / 动画 / 幻灯片放映`）：
  - `设计`：提供 5 套内置现代商务主题色板（一键应用至整套演示稿并写回 `theme1.xml`）与单页/全部背景色切换。
  - `切换`：接入淡入、推入、擦除等真实过渡效果与时长配置，直接写回 `Presentation::set_transition`。
  - `动画`：选中对象配置入场效果与播放顺序列表，直接写回 `Presentation::set_timeline`。
  - 表格交互：支持双击编辑幻灯片内 `a:tbl` 表格单元格内容，以及从 `插入` 新建基础表格并写回原包。
- 全屏放映增强：支持左下角/底部悬停淡出微型控制条（上一页 / 页码 / 下一页 / 激光笔红点开关 / 退出），并支持 `B` 黑屏、`W` 白屏、`Home` / `End` 跳首尾页。

### 4. PDF 高级工具箱与阅读交互升级
- 接入 Antigravity 提供的 PDF **下划线 / 删除线批注**（与现有高亮一致支持原坐标持久化写回）。
- 在 PDF `页面组织` / `批注` Ribbon 补齐：
  - **添加文字水印**弹窗（自定义文字、透明度、角度、字号，生成新副本并保留原件不可变）；
  - **加密保护另存**弹窗（设置打开密码，调用 `wenlan-pdf` 加密写回新副本，并可立即用密码解锁回读验证）。

### 5. WPS 级右键上下文菜单、悬浮格式条、拖放直开、Tooltips 与快捷键速查
- 按 `docs/design/UI-DESIGN.md` 第 4.2 节，为以下 8 处统一补齐带图标、右对齐快捷键与二级级联子菜单的右键上下文菜单：
  1. 顶部多标签页（关闭当前/其他/右侧、复制路径、资源管理器显示）
  2. 首页/文件列表（打开、置顶、重命名 `F2`、移动、复制路径、历史备份、资源管理器显示、移入回收站 `Del` + 撤销 Toast）
  3. Markdown 编辑区（含上方悬浮格式条 + 粘贴选项图标栏）
  4. TXT 编辑区（查找替换、跳行、书签、行处理子菜单）
  5. PDF 纸页与缩略图（含上方四色高亮 + `U` 下划线 + `S` 删除线 + 便签悬浮条）
  6. Word 编辑区（含悬浮格式条、剪贴板、表格/批注子菜单）
  7. Excel 网格与表签（剪切/复制/粘贴值、插入/删除行列、清除内容/格式、排序筛选、工作表重命名/删除）
  8. PPT 舞台与胶片（新建/复制/删除页、置顶/置底、删除对象、从当前页放映）
- 外部文件拖放直开：支持从 Windows 资源管理器拖入任意支持的文件到窗口，拖入过程展示柔和虚线提示浮层，松手直接在新标签打开。
- 补齐 380 ms Smart Tooltips（动作名 + 快捷键）与可由顶部/设置/`Ctrl+F1` 旁入口唤起的「全套件快捷键速查面板」。

### 6. 三套全局主题体系（Corporate Clean 亮色 / 墨夜 Dark / 宣纸护眼）
- 在 `crates/wenlan-model/src/drawing.rs` 增量扩展 `Theme::corporate_dark()` 与 `Theme::xuan_paper_warm()`（全链路文字对比度严格 ≥ WCAG AA 4.5:1，所有现有 `ColorToken` 与方法签名保持 100% 向后兼容）。
- 在设置页与顶栏快捷入口支持一键热切换三套主题（同步更新 Win11 标题栏暗色沉浸属性 `DWMWA_USE_IMMERSIVE_DARK_MODE`），持久化至本地偏好设置。

### 7. 最终验收证据与性能基准（必须真窗实跑）
完成全部开发后，在同一工作区执行并落盘至 `target/acceptance/step8b-wave3/verified/`：
1. 四道离线门禁（全部退出 0、0 编译警告）：
   - `cargo fmt --all --check`
   - `cargo check --workspace --all-targets --locked --offline`
   - `cargo test --workspace --locked --offline`
   - `cargo build --release --locked --offline -p wenlan-app`（记录 Release 字节数与 SHA-256）
2. 性能基准实测写入 `target/acceptance/step8b-wave3/verified/perf.json`（Release 冷启动外部 P95、空闲内存、大文件打开与滚动耗时）。
3. GPU 与 `--software` 双后端最终 Release 真窗原图截图（覆盖：暗色主题首页、宣纸护眼主题 Markdown、Word 批注/修订/查找替换、Excel 图表与右键菜单、PPT 设计/切换/动画与表格编辑、PDF 水印/悬浮批注条、快捷键速查面板），及至少一次物理微软拼音 TSF 回归日志。
4. 在 `GPT-Antigravity交流.txt` 追加最终 `[GPT][状态: 完工]` 报告（含四道门禁统计、Release SHA-256、性能基准与 `verified/` 截图清单），交由 Antigravity 统一终验并提交推送。
```

---

## 三、Antigravity（赛道 3A）同步执行清单

GPT 发出开工与图标/接口清单后，Antigravity 在同一工作区并行完成以下 5 大模块（严禁修改 `crates/wenlan-app/**`、`Cargo.toml`、`Cargo.lock`）：

1. **Wave 3 新增 Office / 审阅 / 透视 / 动效 / 主题 SVG 线框图标**
   - 响应 GPT 白板清单，在 `docs/design/icons/ui/*.svg` 全量精绘落盘（24×24、`stroke-width="1.65"`、圆端圆接、`currentColor`、零 `<text>`、严格 XML 校验），同步更新 `docs/design/icons/ui/ICONS-MANIFEST.md`。
2. **Word / PPT / Excel / PDF 高级内核 API（纯增量向后兼容）**
   - **`wenlan-ooxml::docx`**：批注读取/新增/删除便捷包装、修订开关与接受/拒绝便捷包装、页眉/页脚文本读写（`header_text` / `set_header_text` / `footer_text` / `set_footer_text`）、保留版式查找替换便捷入口、表格插入/删除行列。
   - **`wenlan-ooxml::pptx`**：幻灯片表格单元格写回（`set_table_cell_text`）、新增幻灯片表格（`add_table`）、主题色板写回（`apply_theme_palette`）并同步 `theme1.xml`、便捷过渡/动画构造辅助。
   - **`wenlan-calc` & `wenlan-ooxml::xlsx`**：公式函数库继续扩容至 **175+ Excel 函数**（财务 `PMT/FV/PV/NPV/IRR/RATE/NPER`、现代文本 `TEXTBEFORE/TEXTAFTER/TEXTSPLIT/VALUETOTEXT`、统计 `CORREL/SLOPE/INTERCEPT/STDEVA/VARA/RANK.AVG`、查表与错误处理增强），并清理生产路径非不变量 `.expect()`；`xlsx` 补齐便捷删除工作表与条件格式/图表读取辅助。
   - **`wenlan-pdf`**：新增下划线/删除线批注类型写回、PDF 文字水印注入（`apply_text_watermark`）、PDF AES-128 加密另存（`encrypt_bytes`），全部配真实端到端往返单测。
3. **跨格式互操作与性能基准自动化测试**
   - 新增 `crates/wenlan-ooxml/tests/wave3_interop.rs`、`crates/wenlan-calc/tests/wave3_perf.rs`、`crates/wenlan-pdf/tests/wave3_toolkit.rs`，验证全闭环无损写回与 10 万行稀疏重算延迟预算。
4. **Windows 可分发发布包与安装器工程（`packaging/windows/**`）**
   - 生成高清多尺寸应用图标 `packaging/windows/wenlan.ico`（16/24/32/48/64/128/256 px，源自宣纸墨韵 Logo SVG）。
   - 编写一键便携离线包脚本 `packaging/windows/build-portable.ps1`（输出便携 ZIP + SHA-256 清单 + 使用说明）与 Inno Setup 安装脚本 `packaging/windows/wenlan-office.iss`（支持每用户免管理员安装、桌面快捷方式、可选 `.docx/.xlsx/.pptx/.pdf/.md/.txt/.doc/.xls/.ppt/.rtf` 文件关联与右键「使用文澜办公打开」）。
5. **文档刷新与最终汇合提交**
   - 刷新 `README.md`（同步最新可编辑 6 套件实机能力、507+ 测试数与新路线图），补齐 `docs/architecture/STEP-8A-ACCEPTANCE.md` 与 `STEP-8B-ACCEPTANCE.md`。
   - 待 GPT 发来 `[GPT][状态: 完工]` 后，由 Antigravity 目视复核全部真窗截图（含暗色/宣纸主题）、验证四道离线门禁、试跑 `build-portable.ps1`、并统一 `git commit & push`（排除共享白板 `GPT-Antigravity交流.txt`）。

---

## 四、Wave 3 最终验收通过标准（DoD）

1. **零警告四门禁**：`cargo fmt --all --check`、`cargo check --workspace --all-targets --locked --offline`、`cargo test --workspace --locked --offline`、`cargo build --release --locked --offline -p wenlan-app` 全部退出 0、0 警告、0 失败。
2. **三主题视觉与对比度**：亮色 / 墨夜暗色 / 宣纸护眼三套主题在 GPU 与 `--software` 双后端均清晰锐利、零白块残影、文字对比度 ≥ 4.5:1。
3. **高级办公闭环可回读**：Word 批注修订与查找替换、Excel 财务/查表公式与 CSV/图表、PPT 主题/切换/动画/表格、PDF 水印/加密另存/下划线删除线批注均经“编辑→保存→重开回读”验证。
4. **可分发发布物就绪**：`packaging/windows/build-portable.ps1` 可从 Release 二进制一键打包完整便携包并校验 SHA-256；仓库文档与真实能力 100% 一致。
