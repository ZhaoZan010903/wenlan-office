# Step 6 本地验收 · 文澜桌面主壳与 Markdown、TXT、PDF

本机复核日期为 2026-11-27。**用户已复核通过并批准封口。最后一次标题栏点击修正后的四道门禁已通过，真窗交互、微软拼音、PNG 及性能证据的对应版本见下文。** 下文将本次测过的两个 Release 以 SHA-256 区分。

本地 `main` 从 `a47505de5fa269dcfc17e88a86fe6937d80345cf` 开始，`git pull origin main` 回报已是最新。验收针对该提交之上的工作区源码，正式启动入口为 `target/release/wenlan-app.exe`。应用 UI 使用 [v2.2 设计规范](../design/UI-DESIGN.md) 和 [11 枚 SVG 原稿](../design/icons/)。

## 主壳与编辑器

| 界面 | 本地实现与核验内容 |
| --- | --- |
| 全局顶栏 | 36px 顶栏、56px 品牌区与 24px 宣纸墨韵 Logo。固定首页标签，文件标签前有 16px 格式图标，可单独关闭。“+”提供新建入口，右侧提供 Ctrl+K 搜索。磁盘文件按最近使用和当前目录的文件名查找，澜阁用当前空间的 FTS 查找正文。标题栏右端按窗口 DPI 将三个可视按钮映射到 Win32 原生非客户区，系统处理最小化、最大化/还原和关闭。右键标题栏空白处打开 Windows 系统菜单。 |
| 首页与文件 | 首页提供 Word、Excel、PPT、PDF、Markdown、TXT 六种文件和五种澜阁文稿。文件创建复用现有 OOXML 写出器和 PDF 导出器。文件频道提供最近使用、桌面、我的文档、常用文件夹、可点击的面包屑，以及创建、改名、移动、回收与恢复。桌面和文档路径通过系统已知文件夹解析，支持重定向。 |
| 澜阁、备份与搜索 | 五类文稿使用独立空间和目录树，可置顶、创建子页和切换空间。磁盘文件与澜阁文稿分别存储。页面访问记录供“最近打开”使用。备份、回收站、搜索结果与目录行共用 SVG 图标映射，XLSM 使用带金印的独立资源。空间切换后，打开的标签仍保有所属空间与修订。 |
| Markdown | 28px 菜单、可折叠的文件/大纲栏、约 800px 居中画布。源码、专注、打字机、字数浮层位于底栏。代码块右下角选择语言、软换行、折叠，悬停显示复制。Ctrl+/ 切换源码时保留标题字阶并弱化语法标记。源码、预览与撤销共用编辑历史。 |
| TXT | 六组菜单以及独立的行号、书签槽。26px 底栏可选择编码与行尾，混合换行按文稿实际内容标记。歧义无 BOM 编码仍在预览确认后才绑定。 |
| PDF | 红色文件入口、保存/打印图标及阅读、批注、页面组织三组工具，缩略图/书签可切换，批注列表可开关。底栏显示页码与当前缩放。默认保存副本，显式写回继续校验原件。 |

进入三个编辑器会隐藏 56px 主频道栏。保存、另存为、备份、打印和 Markdown 的 PDF 导出收在左上角文件菜单内。状态与字数、编码或页码位于底栏。“打印”把当前快照交给 Windows 已注册的打印程序。物理打印与后续 XPS 打印链路依路线留待 Step 8A。新建 Office 文件后进入本步的文件预览。电子表格、Word、演示及结构化澜阁文稿的后续编辑器按原路线交付。

## 验收机与依赖

Windows 11 专业版 x64（10.0.26200.9711），Intel Core i5-13490F，10 核 16 线程，32 GiB DDR5-6000，RTX 4060（驱动 32.0.16.1088），项目盘为致态 TiPro7000 2 TB NVMe SSD。桌面分辨率 3440 × 1440，164 Hz。采用 Rust 1.100.0 MSVC、rustfmt 1.11.0、MSVC 19.44、Windows SDK 10.0.26100.0。新 PowerShell 窗口可运行以下命令加载这台机器的用户级构建环境。

```powershell
. "$env:LOCALAPPDATA\WenLan\BuildTools\enable.ps1"
```

新机项目目录为空，先克隆仓库，再在 main 实跑 pull 并核对完整 HEAD。首次基线执行 `cargo fetch --locked` 填充缓存。接入 iced 的原生 SVG 渲染需要 resvg/usvg，锁文件新增 17 个包，并登记本地 wenlan-ooxml 依赖。原锁定包均保留原版本。最终锁文件也已 `cargo fetch --locked`。下述编译、测试和 Release 构建均使用锁定依赖离线运行。

## 最终四道离线门禁

下表按执行顺序列出 PowerShell 实测的命令总耗时。验收程序 SHA-256 为 `8907e8f0cb298bc785c2a026a2b6edc11b6fcfac3aa09deeb9d608db357639e9`。[计时与退出码](../../target/acceptance/step6/gates.json)

| 门禁 | 实测结果 | 耗时 |
| --- | --- | ---: |
| [`cargo fmt --all --check`](../../target/acceptance/step6/fmt.log) | 通过，退出码 0 | 1.493 s |
| [`cargo check --workspace --all-targets --locked --offline`](../../target/acceptance/step6/check.log) | 通过，0 警告 | 1.997 s |
| [`cargo test --workspace --locked --offline`](../../target/acceptance/step6/test.log) | 425 通过，0 失败，12 个显式忽略 | 40.760 s |
| [`cargo build --release --locked --offline -p wenlan-app`](../../target/acceptance/step6/release.log) | 通过，生成 x64 Release 程序 | 20.916 s |

12 个显式忽略包括 3 个需要交互式 Windows 桌面和微软拼音的测试、9 个需要外部 Office/LibreOffice 样本或已安装应用的互操作测试。其中本步要求的写作真窗用例已另行以 `--ignored` 对上一版 Release 运行，结果列于下节。

原有 `--probe`、`--probe-worker`、`--iced-ime`、`--software` 入口均保留。工作区的 `unsafe_code = "forbid"` 与 app 的 `deny` 保持生效，产品 FFI 集中在 `platform/windows/`，逐处说明理由与安全条件。全仓 Rust 源码中 `todo!()`、`unimplemented!()` 命中均为 0。`wenlan-model` 保持纯 std。壳层与文稿主题替换测试通过。标题按钮另有 DPI 边界和 Win32 隐藏窗口非客户区命中专项 2/2，覆盖 100%、125%、150%、200% 缩放。上一版真窗可见 Win11 贴靠布局浮层，但点击未最大化。现由标题按钮捕获鼠标，在原按钮内松开才分派系统命令。隐藏 HWND 已收到最小化、最大化、关闭、还原各一次，并已核对拖出/取消不会触发。用户按 Esc 停止了最后一次 Release 真窗复验。[标题栏专项](../../target/acceptance/step6/caption-hit-test.log)

## 微软拼音真窗回归

本节与下文截图、性能结果对应桌面取证版 `758bd839fc1ba9e36153670a3534b1d2fe6e194797c6ff56573dec9eb2c25424`。

上一轮的 TXT 在两个窗口交接前台时返回 `E_ABORT`。Windows 的前台窗口、实际焦点和编辑器首帧是三个不同的就绪条件。现在对同一进程的可见客户区做实际命中检查，等待该文档的真实渲染帧，确认新窗口已取得前台与键盘焦点，再释放前一窗口。测试会校验接收输入的 HWND 归属当前测试启动的 PID。

另一个问题来自这台机器对物理导航键的扫描码映射。Home / Right 被报告为没有扩展前缀的 0x47 / 0x4D，兼容层可能将其解释为数字键盘键，影响 Shift 选区。测试按独立导航键发送带 E0 的扫描码，在编辑器确认每个选区端点后再释放 Shift。本次显式为测试进程激活微软拼音，系统默认输入法保持原设置。

| Release GPU 真窗 | TSF 替换范围（UTF-16） | 提交次数 | Ctrl+S 磁盘回读 | 一次 Ctrl+Z 再保存 | 原件备份 |
| --- | --- | ---: | --- | --- | --- |
| Markdown | `1..3`，选中“旧字” | 1 | 甲你好乙 | 甲旧字乙 | 导出后字节一致 |
| TXT | `1..3`，选中“旧字” | 1 | 甲你好乙 | 甲旧字乙 | 导出后字节一致 |

两个窗口由同一个集成测试依次真正打开。验收时长为 7.05 秒。日志记录选区为 `anchor=1 head=3`、预编辑事件以及单次提交。[测试输出](../../target/acceptance/step6/writing-ime-release.log) · [Markdown TSF](../../target/acceptance/step6/writing-md-tsf.log) · [TXT TSF](../../target/acceptance/step6/writing-txt-tsf.log)

## 存储并发与冲突处理

之前的文件绑定会先读工作区修订，再分别创建隐藏草稿页和写入绑定。多个连接同时打开同一文件时，后一连接可能使用过期修订，或留下一页没有绑定的草稿。现在同一笔 `BEGIN IMMEDIATE` 内查找、创建、记录绑定，竞争者复用已存在的文稿 ID。绑定修订的条件更新仍能拒绝来自过期窗口的保存。

可写连接使用 5 秒 `busy_timeout`。文件、草稿、FTS 和迁移写入在读取待修改状态之前取得写事务，单条写入复用已有写事务或自行开启 Immediate。初始化 WAL 的竞争单独限时重试。检索、摘要和草稿回读使用只读快照。SQLite 的超时上限仍然生效，下面的结论限于这次运行的并发负载。

压测每轮同时放行三个独立文件连接和一个 FTS 写连接。三个连接竞争同一文件绑定，并分别对各自的 TXT 草稿提交四个修订。每轮重开核对实际字节、唯一绑定、隐藏草稿页数量和 FTS 命中。绑定修复后五次运行共 40 轮、480 次草稿提交。扩大单条写与迁移事务审计后，再独立运行四次，共 32 轮、384 次草稿提交，全部通过，均未出现 `SQLITE_BUSY`。存储专项共 53 项通过、1 项外部互操作样本显式忽略，壳层冲突专项 8/8 通过。[首轮本地文件专项](../../target/acceptance/step6/local-concurrency.log) · [重复压测之一](../../target/acceptance/step6/sqlite-stress-4.log) · [审计后四次压测](../../target/acceptance/step6/write-audit-stress.log) · [存储专项](../../target/acceptance/step6/write-audit-storage-test.log)

外部改写或替换原件后，Ctrl+S 保留外部文件，界面显示对应文稿的保存失败弹窗，可另存为。后台任务按标签 ID 和修订接收回执，已有弹窗关闭后会显示待处理的失败提示。两个窗口同时编辑同一草稿时，失败方重试不会取得对方修订的写权限。验证覆盖原件恢复、草稿重开和另存文件字节。日志见 [壳层专项](../../target/acceptance/step6/shell-conflicts.log)。

首次打开文件还要处理解码与绑定之间的竞争。如果另一窗口已经写入草稿，当前窗口按该修订重新读取、解码实际字节。发布磁盘原件后，回执只确认本窗口提交的修订。另有确定性交错用例核对失败绑定会回滚私有页、真实绑定和变更日志，并核对后续草稿不被旧窗口冒领。本地文件专项 13/13，壳层与捕获专项 14/14。[本地文件专项](../../target/acceptance/step6/sqlite-snapshot-revisions.log) · [壳层专项](../../target/acceptance/step6/shell-snapshot-revisions.log)

冻结源码后按相同负载再启动四个独立测试进程，合计 **32 轮、384 次草稿提交、0 次 BUSY**。各进程耗时 1.27、1.28、1.29、1.24 秒。此数仅计最终专项，整套门禁还另行执行了同一用例的 8 轮。[最终四次压测](../../target/acceptance/step6/sqlite-final-stress.log)

## 真窗 PNG 目视审查

捕获使用正式 iced 顶级窗口的渲染帧。样例经过实际建档、打开与绑定，四个默认视图在同一窗口依次打开。额外两图分别展示完整磁盘格式和澜阁类型。下表中的图片均已逐张打开检查。

| 真窗样张 | 目视记录 |
| --- | --- |
| [首页 · GPU](../../target/acceptance/step6/01-file-center.png) | 左上主 Logo 与频道栏对齐。两行卡片分为六类磁盘文件和五类澜阁文稿。最近打开的名称前有格式图标。 |
| [Markdown · GPU](../../target/acceptance/step6/02-markdown.png) | 顶栏六项菜单、左侧大纲、居中无框画布和 26px 状态栏各自可读。两行待办框与正文对齐，围栏的语言、软换行与折叠均可见。 |
| [TXT · GPU](../../target/acceptance/step6/03-text.png) | 六组菜单、行号与书签槽清楚，首行及末行可读。底栏显示 UTF-8 BOM 和原件的混合行尾。 |
| [PDF · GPU](../../target/acceptance/step6/04-pdf.png) | 红色文件按钮、三组工具、缩略图、正文及页码可见。右侧批注默认收起，底部缩放显示实际百分比。 |
| [Markdown · 软件渲染](../../target/acceptance/step6-software/02-markdown.png) | tiny-skia 路径下品牌和格式 SVG 均可见，标题、待办框和围栏控件完整，菜单与状态栏清晰。 |
| [文件频道 · GPU](../../target/acceptance/step6/05-files.png) | 快速访问、目录面包屑、文件名称和格式图标可辨。七个样本涵盖 DOCX、XLSX、XLSM、PPTX、PDF、MD、TXT。 |
| [澜阁频道 · GPU](../../target/acceptance/step6/06-library.png) | 知识目录展示五类澜阁文稿及父子层级。当前空间的树中没有磁盘文件。 |

目视第一版时，两种任务框使用了宽度不同的字体字符。现使用同宽主题矢量方框，排版回归还核对两行文字起点。交互检查时发现 PDF 固定缩放值漏掉百分号，已统一下拉选项和状态栏的格式。交互抽查时实际展开了 Markdown 字数浮层、TXT 编码菜单与 PDF 缩放菜单。菜单向上展开，八个 PDF 缩放档从 50% 到 400% 均可见。点击 125% 后，正文缩放，底栏显示 125%。最终 PNG 均为 1380 × 832，显示缩放 100%。样张内未见文字裁切、控件重叠或品牌变色。

## Release 启动与内存

所有样本都使用桌面取证版 `758bd839fc1ba9e36153670a3534b1d2fe6e194797c6ff56573dec9eb2c25424`、wgpu 后端、1380 × 832 客户区和 100% 缩放。60 次独立进程启动都设置了 `--capture-hold-ms 5000`。前 20 次首页启动各用一个新配置，后 20 次复用同一配置，操作系统磁盘缓存始终保留。Markdown、TXT、PDF 和文件频道另各启动 5 次。60 次都生成了对应 PID 和视图的首帧记录并正常退出，失败 0，超时 0。

启动表单位为毫秒。前三列计时从应用解析启动参数到收到实际渲染帧。后三列由外部进程从创建进程前一直计到获得首帧标记，含进程加载、标记写入和轮询。P95 取排序后第 19 个样本。

| 首页启动 | 次数 | 应用内 P50 | 应用内 P95 | 应用内最大 | 外部 P50 | 外部 P95 | 外部最大 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 新配置 | 20 | 836 | 849 | 862 | 862.96 | 882.47 | 887.83 |
| 复用配置 | 20 | 829 | 872 | 877 | 855.93 | 897.88 | 898.53 |

在首帧标记后 2 秒按进程 PID 读取内存，每个窗口驻留 5 秒。下表单位为 MiB（1,048,576 字节）。“最大”是该组采样点的最大观测值。编辑器样本大小分别为 发布记录.txt 15,873 字节、工作记录.md 3,520 字节、评审材料.pdf 76,704 字节。

| 视图 | 进程数 | Private Bytes 中位数 | Working Set 中位数 | Private Bytes 最大 | Working Set 最大 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 首页（空闲） | 20 | 272.98 | 229.76 | 275.46 | 232.68 |
| 文件频道 | 5 | 271.95 | 229.70 | 274.71 | 232.82 |
| Markdown | 5 | 365.84 | 271.29 | 366.32 | 271.89 |
| TXT | 5 | 374.50 | 255.59 | 375.84 | 256.04 |
| PDF | 5 | 312.66 | 237.96 | 313.24 | 238.59 |

本机两种启动的外部 P95 均低于 3,000 / 1,500 ms。文件中心与三个单编辑器的所有私有字节采样均低于各自的 350 / 650 MiB 预算。架构参考机为 4 核、8 GiB、集显、60 Hz、125% 缩放，本次数据用于上述独显机器的本地复核。[参考口径](STEP-0.md) · [原始计时、字节数与输入 SHA-256](../../target/acceptance/step6/startup-memory.json)

## 本地产物与停点

当前 Release 的 SHA-256 为 `8907e8f0cb298bc785c2a026a2b6edc11b6fcfac3aa09deeb9d608db357639e9`，程序大小 42,178,560 字节。停止桌面控制后按所有文件的逻辑长度盘点 `target/`，共 26,180 个文件、**11,965,986,197 字节（11.1442 GiB），0 BMP**。本地图片、性能原始文件及程序由 Git 忽略。

仓库停在 Step 6 本地工作区，HEAD 仍为 `a47505de5fa269dcfc17e88a86fe6937d80345cf`。用户复核通过后，本报告随 Step 6 的独立提交封存。最终标题栏修正版尚待实窗核对最大化、还原和关闭，并用同一哈希复采微软拼音、七张 PNG 与性能。

## 本地复核入口

在仓库根目录按顺序运行门禁与专项。真窗输入需要解锁的 Windows 桌面及已安装的微软拼音。可执行文件和日志使用绝对路径，以兼容 Cargo 在成员 crate 目录启动测试的行为。

```powershell
. "$env:LOCALAPPDATA\WenLan\BuildTools\enable.ps1"
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline
cargo test --workspace --locked --offline
cargo build --release --locked --offline -p wenlan-app
cargo test -p wenlan-app --lib concurrent_binding_draft_and_fts_commits_survive_reopen --locked --offline -- --nocapture

$env:WENLAN_IME_APP = (Resolve-Path target/release/wenlan-app.exe).Path
$evidence = New-Item -Force -ItemType Directory target/acceptance/step6
$env:WENLAN_IME_EVIDENCE = $evidence.FullName
cargo test -p wenlan-app --test ime_windows desktop_writing_pinyin_replaces_and_undoes_in_real_markdown_and_txt --locked --offline -- --ignored --nocapture
```

真窗样张使用临时本地资料生成。普通启动可直接打开自己的文件或通过 `--profile` 指定单独的本地配置。下列两条主命令分别输出四张 GPU 样张和一张软件样张，文件、澜阁可以单独取图。

```powershell
.\target\release\wenlan-app.exe --capture-step6 target\acceptance\step6
.\target\release\wenlan-app.exe --software --capture-step6 target\acceptance\step6-software --capture-screen markdown
.\target\release\wenlan-app.exe --capture-step6 target\acceptance\step6 --capture-screen files
.\target\release\wenlan-app.exe --capture-step6 target\acceptance\step6 --capture-screen library
```

性能模式跳过截图样本的创建。使用 `--measure-step6 <输出目录> --profile <配置目录> --capture-screen <视图> --capture-hold-ms 5000 [文件或目录]`，按输出 JSON 的 PID 读取 Windows 的 `PrivateMemorySize64` 与 `WorkingSet64`。本机批量脚本及逐进程记录均在验收目录内。[采样脚本](../../target/acceptance/step6/measure.ps1) · [全部原始数据](../../target/acceptance/step6/startup-memory.json)
