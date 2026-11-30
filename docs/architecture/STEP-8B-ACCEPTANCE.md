# Step 8B · Wave 3 本地交付验收

2026 年 11 月 30 日在 Windows 11 专业版（build 26300）、Core i7-1165G7、Intel Iris Xe 上运行。Rust/Cargo 为 1.100.0，目标为 `x86_64-pc-windows-gnullvm`。本页的数字来自最终 Release、工作区测试输出和实际 ZIP。Wave 2 的历史结果单独归档在 [Step 8A](STEP-8A-ACCEPTANCE.md)。

## 已交付的交互与格式能力

| 范围 | 本轮核对 |
| --- | --- |
| 桌面外壳 | 明亮、墨夜、宣纸通过全局主题映射覆盖桌面与原生控件。右键命令随 Word 正文/表格、Excel 网格/工作表标签、PPT 对象/胶片及 PDF 页面/缩略图切换；另提供查找替换与快捷键速查。127 枚注册 UI SVG（本轮新增 24 枚）逐个加载、检查尺寸和可见笔画并检查图稿重复。 |
| Word | 审阅抽屉联动批注、跟踪修订、逐条接受/拒绝及保存重开，含页眉/页脚、表格操作。正文、大纲和抽屉使用同一主题滚动条。 |
| Excel | 函数选单引用引擎的同一目录，去重实数为 **209 个函数名（含别名）**，覆盖 202 项交付目标。逐个调用检查名称分派，另有财务、统计和文本等样例的结果断言。图表、条件格式、透视和工作表增删的保存重开有专项用例。 |
| PowerPoint | 表格解析按 DrawingML 命名空间识别颜色。逐 run 保留显式 RGB，继承段落属性并解析主题方案色。缺省字色按实际填充的 sRGB 相对亮度取黑/白中对比更高的一色。五套演示方案的默认表格都有 AA 回归断言。插表按已有对象矩形寻找空白带；空间不足时给出提示。 |
| PDF | 下划线、删除线、斜向英文和中文水印、AES-128 加密副本与密码重开。桌面测试核对工具操作、当前编辑状态及原件保护。 |
| 文件与分发 | 六类原生编辑入口沿用 Wave 2 保存链路。便携目录优先于常规用户目录，显式 `WENLAN_PROFILE` 仍优先。可选外部转换器使用 `WENLAN_LIBREOFFICE`。 |

## 四项离线门禁

| 命令 | 最终执行结果 |
| --- | --- |
| `rustfmt --edition 2024 --check --config skip_children=true <本轮全部 .rs>` | 70 个文件全部通过，退出 0。 |
| `cargo check --workspace --all-targets --locked --offline` | 退出 0，0 警告，1.69s。 |
| `cargo test --workspace --locked --offline` | 退出 0，80 份测试汇总共 **546 通过 / 0 失败 / 14 忽略**，0 警告。测试产物准备耗时 40.58s。 |
| `cargo build --release --locked --offline -p wenlan-app` | 退出 0，0 警告，2m 30s。Release EXE 为 63,336,448 字节。 |

另行运行 `cargo test --workspace --locked --offline --test word_package --test slides --test xlsx_workbook -- --ignored`。三个专项全部通过，分别只读使用相邻 `.toolchains/office10-samples` 中四份 Word 校样、含七个字符 run 和动画时间线的 PPT 校样、40,002 单元格与分页设置的 Excel 校样。主门禁中的 14 个忽略保留原计数。

`Cargo.toml`（含各 crate）和 `Cargo.lock` 相对基线无改动。`cargo tree -p wenlan-model -e normal --locked --offline` 只列出自身。格式门禁使用工具链目录内的 `rustfmt 1.11.0-stable`，以 `git ls-files -m -o --exclude-standard -- '*.rs'` 去重枚举 70 个文件，逐文件按 edition 2024 检查；`skip_children=true` 避免重复递归。

## 九张真实窗口截图

原始 PNG 和同名 JSON 位于 `target/acceptance/step8b-wave3/verified/`。每份 JSON 记录进程、真实窗口尺寸、后端和帧时刻。八张来自 wgpu，一张来自单独启动的 `--software` 进程（tiny-skia）。九张均为 **1380 × 832、100% DPI**。编辑器截图等待标题栏连续两帧稳定，避免采入新标签文字仍在上传的过渡帧。

| 文件名 | 窗口核对点 |
| --- | --- |
| `01-home-light-gpu.png` | 明亮首页，六种新建卡片、文件表及路径均可读。 |
| `02-home-dark-gpu.png` | 墨夜首页，按钮文字、筛选、卡片和选中态在深底上可辨。 |
| `03-home-warm-gpu.png` | 宣纸首页，壳层与卡片暖色有层次，六类编辑入口布局一致。 |
| `04-home-dark-software.png` | 独立软件进程的墨夜首页。壳层、卡片、侧栏和文件表四个取样点与 GPU 逐通道相同。 |
| `05-word-review-drawer.png` | 查找“交付”及替换栏、1 条批注和 2 条修订同屏。正文右侧常态滑块可见宽度 3 px，中心像素 RGB(175,188,204)，鼠标命中范围保留 9 px。 |
| `06-excel-analysis-charts.png` | 预算工作表标签和搜索入口、D2 公式 `=B2-C2`、结果 17,500、四项原生图表数据及透视总计 372,450 同屏。 |
| `07-ppt-design-table.png` | 标题、副标题、三列表格互不遮挡，胶片与备注同时可见。表头 RGB(30,97,70) 配白字，实测对比度 **7.36∶1**。 |
| `08-pdf-toolkit.png` | 两页缩略图、带批注的页面、下划线、删除线、水印与加密入口可见。 |
| `09-shortcuts-cheatsheet.png` | 快捷键弹层含搜索框、操作名与对应按键，滚动列表和关闭按钮均在窗口内。 |

整幅墨夜图对比中，94.49% 的像素 RGB 三通道完全一致，通道绝对误差均值为 1.58/255。两进程的临时文件名和文字抗锯齿也计入了差值。首页壳层在明亮、墨夜、宣纸分别采到 RGB(238,242,246)、(23,33,44)、(243,237,225)。

## Release 性能

| 指标 | 样本 | P50 | P95 |
| --- | ---: | ---: | ---: |
| 冷配置启动至首页首帧 | 10 个新进程 | 436.60 ms | 493.15 ms |
| 热配置启动至首页首帧 | 10 个新进程 | 453.81 ms | 477.71 ms |
| 空闲首页私有工作集 | 20 个进程 | 180.93 MiB（189,714,432 字节） | 182.50 MiB（191,369,216 字节） |
| 10 万行全量重算 | 5 个工作簿 | 84.60 ms | 91.50 ms |
| 10 万行单格编辑后增量重算 | 5 个工作簿 | 86.04 ms | 95.10 ms |

| 全局主题操作 | 偏好持久化及 UI 状态更新 | 至观察到目标主题帧 |
| --- | ---: | ---: |
| GPU 明亮 → 墨夜 | 1.93 ms | 101.86 ms |
| GPU 墨夜 → 宣纸 | 2.09 ms | 105.04 ms |
| 软件 明亮 → 墨夜 | 2.09 ms | 126.97 ms |

构建 `wave3_recalc` 示例后，`crates/wenlan-app/examples/measure-wave3.ps1 -Runs 10` 写入 `target/acceptance/step8b-wave3/verified/perf.json`。冷、暖均为新进程；冷启动新建空配置，暖启动复用最后一份初始化配置，Windows 文件缓存保留。外部时钟从创建进程前到原子发布首个真实窗口帧标记。启动与内存使用最近秩分位数。空闲内存在首帧后一秒按 PID 读取 Windows 的 Working Set – Private。

重算每轮创建新工作簿，10 万个非空输入，公式分别为 SUM、AVERAGE、STDEV.P 和依赖汇总值的 PMT。全量计时从填表后开始；增量含单格写入和重算。三项统计均覆盖十万行区域，每轮同时断言编辑前后 SUM 值。主题的帧耗时包含采样回读，代表用户能观察到新主题的这次测量。原始进程号、每轮数值和可执行文件摘要可在 JSON 中交叉核对。

## Windows 分发与证据边界

在 PowerShell 7.6.9 运行 `.\packaging\windows\build-portable.ps1 -Version 0.1.0 -SkipBuild`，并用 Windows PowerShell 5.1 在独立临时目录复跑。两份 ZIP 均通过 CRC、条目和清单校验。以下指交付在 `target/dist/` 的包。

| 产物 | 字节 | SHA-256 |
| --- | ---: | --- |
| `wenlan-office-0.1.0-windows-x64-portable.zip` | 23,979,117 | `4cf3a323ff50417f4db859ea82597fc7d7e5ae232963adcd22dc451a3ae3ab9b` |
| 包内及 `target/release/wenlan-app.exe` | 63,336,448 | `777c5a6fca14a8bd4da25fb66fca5dcb8e5a96501e0b74f0f51a601d5135c459` |

归档内含 `wenlan-app.exe`、`wenlan.ico`、`README-PORTABLE.txt`、`wenlan-software.cmd` 和 `portable-data/`。ICO 的七档尺寸为 16、24、32、48、64、128、256 px。独立计算的两条摘要与 `.sha256.txt` 相符。最终包另解压至空目录，直接启动得到“文澜 WenLan · 本地办公”原生窗口，工作库位于 `portable-data/workspace.sqlite`，正常关闭返回 0。

- 本轮交付 Inno Setup 6 的每用户安装脚本与多尺寸 ICO。分发实测覆盖便携版的解压、启动、配置落盘和关闭；安装向导及不同 Windows 机器另行验证。
- 交互式微软拼音专项需要可控制的 Windows 桌面。保留的历史 `verified/ime/native-probe.log` 和 `office-probe.log` 记录了 `0x80070005`（访问被拒绝）；本轮的九张真窗和默认测试不作为一次新的物理拼音验收。Wave 2 的历史实测见前述报告。
- Office、WPS、Typora 和 Poppler 的既有互验范围见各格式与编辑内核阶段报告。本轮物理夹具回归与启动第三方应用回读分别记账。签名、保护区、VBA 只读等格式限制继续生效。
- 全部构建、试跑配置和解压验证使用 D 盘。本次独立临时目录已清理；PNG、日志、perf.json 及分发包按仓库规则留在被忽略的 `target/` 中。清理后 `target/` 按文件长度合计 31,515,065,586 字节（29.35 GiB，按路径统计，硬链接可重复计入），BMP 及 `.wave3tmp` 均为 0。
