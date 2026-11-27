# Step 3.5 · Windows 本地渲染与输入探针

**Step 3.5 本地架构验收通过。** Windows 11 现代微软拼音在静止预编辑中纯滚轮滚动时保留旧候选位置，已在本机文澜与独立 Microsoft Edge 输入区交叉实测。保留原始像素断言及其失败结果，以便后续 Windows/输入法版本复核。Step 6/7 在各编辑器中评估组合范围滚出视口时的处理策略。

Windows x64 探针依赖 `wenlan-model`。顶栏控制页面重放后端、视图缩放、滚动与冻结偏移。正文使用 Parley 系统字体、字素命中和临时标记区。[锁定版本与数据边界](STEP-0.md)

## 构建与启动

```powershell
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline
cargo test --workspace --locked --offline
cargo build --release --locked --offline -p wenlan-app
.\target\release\wenlan-app.exe
.\target\release\wenlan-app.exe --software
```

默认 Windows 宿主为 TSF。`--iced-ime` 单独启动 iced/winit 的原生输入路径，供 A/B 比对。顶栏 CPU 切换在同一窗口以 Vello CPU 重放页面。`--software` 在启动时同时选择 Vello CPU 和 tiny-skia 软件窗口。编辑会话由启动器通过匿名管道接收并保存在本机内存，关闭程序即释放。调试用环境变量 `WENLAN_PROBE_TRACE` 必须指向用户选定的本机文件，启用时会记录测试正文的组合输入与窗口几何。

## 真实设备与依赖修正

本机图形适配器为 Intel Iris Xe Graphics。完整窗口首次运行暴露了上游 iced_wgpu 创建 Device 时硬编码的两组绑定上限。Hybrid 的 strips 着色器声明了四组绑定。仓库的 Cargo patch 只改真实窗口创建 Device 时的请求值。上游 0.14.0 发布包 SHA-256 为 `ff144a999b0ca0f8a10257934500060240825c42e950ec0ebee9c8ae30561c13`。[补丁与 MIT 来源](../../vendor/iced_wgpu/WENLAN.md)

GPU 用 Vello 写 `Rgba8Unorm` 离屏纹理，iced 的窗口 render pass 采样并进行预乘 alpha 合成。上游 Hybrid 跳过彩色字体中的位图/COLR 字形，探针对相应字形运行做 CPU 栅格化并上传透明图像。正常交互无需把 GPU 页面复制回系统内存。像素比对测试使用显式截图读回。测试通过 `WENLAN_RENDER_EVIDENCE` 指定的本机目录输出样张。

## 验收方法

- `render_frame` 同帧叠加 iced 图元和页面，比较 1×、2× 页面上的中文、半透明、图片、轮廓、边界和裁剪。另测彩色 Emoji、设备销毁回调及新设备首帧。
- `render_surface` 通过真正的 Windows HWND 呈现画面，调整尺寸、重配并重建 Surface，重新呈现。Surface 自发丢失取决于系统与驱动；该场景通过显式销毁并重建执行。
- `--verify-recovery` 在独立窗口构造存在预编辑、替换选区与撤销历史的会话。启动器跨两个 GPU 工作进程保留同一份会话，检查完整软件窗口上的重放。可用 `Start-Process -Wait -PassThru` 检查诊断进程退出码。
- `editor_input` 和窗口测试检验预编辑的临时投影、选区替换、重复事件、真实重复字符、单次撤销、取消、失焦、字素边界、UTF-16 ACP 及字体回退。测试覆盖四种文稿缩放、四种系统 DPI、两轴冻结组合、负屏幕坐标与软换行亲和性。
- 真机微软拼音测试打开专用窗口，将输入限定到当前前台的测试 HWND，并恢复原先的输入配置。布局回调记录物理屏幕矩形，窗口捕获单独验证候选条的可见位置。左侧异 DPI 副屏需要对应硬件。

## 本机图形实测

2026-11-27 的 Windows x64 工作区验收使用已下载的 Cargo registry 和锁文件。另一个从空目录开始的 target 也完成了离线 release 构建。标准 target 的探针为 `target\release\wenlan-app.exe`，19,649,536 字节，SHA-256 为 `94cd8e92b31d1dd51575951205b8dfe71ce3aa4af61ce9ba8bfd1e8d9d882a1d`。

| 命令 | 结果 |
| --- | --- |
| `cargo fmt --all --check` | 退出码 0，无输出 |
| `cargo check --workspace --all-targets --locked --offline` | 退出码 0，零警告 |
| `cargo test --workspace --locked --offline` | 退出码 0，165 通过、0 失败、3 忽略。默认忽略项为 2 个前台微软拼音用例及 Step 2 的 LibreOffice 实机用例 |
| `cargo build --release --locked --offline -p wenlan-app` | 退出码 0，交付 exe 构建成功 |
| `cargo tree -d --locked --offline` | 退出码 0，图形与字体依赖的两个重复项为 skrifa 和 kurbo，见 [Step 0 精确版本表](STEP-0.md) |

- Windows 驱动使用 Intel Iris Xe、Vulkan、`Bgra8UnormSrgb` 窗口格式。100% / 200% 下分别检查 4,928 / 19,712 个页面像素，中文与裁剪叠层样本的最大通道差均为 1。另以 Parley 的推进宽度和行高核验彩色字形；人物与电脑组合字形的墨迹为 21×22 → 40×42 像素，绿叶为 18×20 → 34×40 像素。
- 同一 HWND 以 160×96 呈现，调整到 224×128 后重配，再释放 Surface 并从同一 HWND 创建新 Surface，三次都呈现了正文。诊断窗口另连续销毁两个已用于窗口呈现的 Device，两次均触发真实设备丢失回调，最后由完整软件窗口恢复 125% 视图、冻结偏移、预编辑和一次已有撤销操作。
- 本机系统只枚举到 `DISPLAY1`，1920×1080、原点 (0, 0)，实测系统 DPI 为 100%。四档文稿缩放的真窗数据与四档系统 DPI 的坐标自动化分开统计。

## 人工复核

本机为 Windows 11 专业版 build 26300.9974、简体中文微软拼音、Intel Iris Xe 驱动 27.20.100.9664。交付版真机专项共 8 项，7 项通过、1 项失败。下表的距离为物理像素，以组合文本行底至候选条第一处蓝色选中标记为准。

| 操作 | 实测 |
| --- | --- |
| 分别以 100%、125%、150%、200% 文稿缩放打开候选条 | 四档均可将“甲旧字乙”的选区替换成“你好”。提交生成一次撤销，Ctrl+Z 恢复原文和选区。在本机浅色候选主题下，蓝色标记相对组合区左下均为 (+6, +10) |
| 保持预编辑并将窗口向右移动 36、向下移动 28 | 行底 448 → 476，标记 458 → 486，间距保持 10 |
| 保持 `ni'hao`，只滚动正文 28 | TSF 重新查询到行底 448 → 420，标记仍在 458。等待 3 秒后间距为 38，真窗像素断言失败 |
| 保持 `ni'ha`，滚动后继续输入最后一个 `o` | 同一组合的标记随真实输入更新到 430，与新行底 420 相距 10。空格选词、撤销和原选区恢复均通过 |
| 独立注册的 Windows 测试窗口，单一 TSF 文本存储 | 收到微软拼音预编辑序列及一次“你好”提交 |

交付版在 `target/step35-evidence/frozen-release/verify-*` 留存实测日志和屏幕截图。四档文稿缩放的“行底 / 蓝色标记”依次为 420 / 430、427 / 437、434 / 444、448 / 458。验收读取进程输出的编辑器状态，核对输入前与撤销后均为原文、正向选区 UTF-8 字节 3..9、无草稿、撤销栈空。首轮有两次桌面前台干扰，原始结果单独保留。以上四档数据来自完成上述状态核对的复跑。

探针发出了文本存储与上下文所有者两路布局通知，日志可见输入法随后调用了 `GetTextExt`。微软 SampleIME 在输入法一侧决定何时移动候选窗口。已在此机器上试验原生 caret 更新，并检查候选 UI element；静止组合在本次配置下没有暴露可操作的候选元素。上述结论限定于本机输入法和显示配置。[微软 SampleIME 的候选布局处理](https://github.com/microsoft/Windows-classic-samples/blob/main/Samples/IME/cpp/SampleIME/CandidateListUIPresenter.cpp#L936-L942) · [TSF 上下文布局通知](https://learn.microsoft.com/en-us/windows/win32/api/msctf/nf-msctf-itfcontextownerservices-onlayoutchange)

收口时在同一 TSF 布局路径追加了一次 Win32 `NotifyWinEvent(EVENT_OBJECT_LOCATIONCHANGE, hwnd, OBJID_CARET, CHILDID_SELF)` 对照。滚动后输入法两次查询到新矩形 (572, 392, 624, 420)，日志记录了额外位置通知。3 秒后的系统候选蓝标仍在 458，垂直间距仍为 38 像素。交付版沿用原 TSF 通知路径。实验截图、坐标和日志位于本机 `target/step35-evidence/win-event/verify-scroll/`。

在同机 Microsoft Edge 158.0.4370.33 的本地可编辑区域，用微软拼音输入 `ni'hao`，系统候选蓝标出现在 (265, 419)。只滚动一格，滚动量从 112 变为 212，输入行标记底边从 402 变为 302。等待 3.2 秒后蓝标仍在 (265, 419)。再输入字母 A，同一组合变为 `ni'hao'a`，蓝标立即移到 (265, 319)。事件记录中只有一次组合开始，期间没有组合结束。截图及对应事件保存在 `target/step35-evidence/native-control/`。两种应用一致的实测结果，将这个现象界定为本机 Windows 11 现代微软拼音的系统行为边界。文澜已准确上报 `GetTextExt`，继续输入或实际移动窗口时可以重新定位。

以下命令可在浅色微软拼音候选主题下独立复现滚动断言。测试将实际按键发给专用前台窗口，截图、矩形和输入日志存入指定目录。将场景改为 `move` 或 `scroll-next-key` 可复核另外两个动作。

```powershell
$env:WENLAN_IME_APP = (Resolve-Path .\target\release\wenlan-app.exe).Path
$env:WENLAN_IME_EVIDENCE = Join-Path (Resolve-Path .\target) 'step35-qa\ime-scroll'
$env:WENLAN_IME_MEASURE_LIGHT_THEME = '1'
$env:WENLAN_IME_SCENARIO = 'scroll'
cargo test --locked --offline -p wenlan-app --test ime_windows desktop_probe_replaces -- --ignored --nocapture --test-threads=1
```

### 双击试打

1. 打开 release 探针，选中第一行的几个字，切到微软拼音中文状态，键入 `nihao`。选择「你好」。按一次 Ctrl+Z，核对原文字和选区，再用 Ctrl+Y 重做。
2. 按 Esc 取消第二次组合，分别试点击另一处与切换窗口。核对未确认的文字消失，已确认的文字保留。
3. 在每档缩放打开候选条，用滚轮纵移、Shift+滚轮横移，切换冻结偏移并拖动窗口。观察候选条与同一光标行的间距。连接左侧副屏时，在两块屏幕上重复并跨过 DPI 边界。
4. 切换顶栏 GPU/CPU，对比文字、Emoji、选区与临时下划线。另用 `--software` 验证纯软件呈现。
