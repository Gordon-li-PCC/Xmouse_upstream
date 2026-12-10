<p align="center"><img src="assets/branding/logo-256.png" width="140" alt="XStreamPad logo"></p>

# XStreamPad · X流柄 — 完整源码 / Complete source for review

**XMouse 上游审阅分支 · 1.2.1c 正式版源码（Cargo：`1.2.1-c`）**

本分支 `XStreamPad-完整源码` 提供 XStreamPad 1.2.1c 的完整发行源码，供 [XMouse 原作者 thedarkcr0w](https://github.com/thedarkcr0w/Xmouse) 及其他开发者审阅、交流，并为后续逐项贡献做准备。感谢原作者分享 XMouse，并在沟通中支持免费公开使用和通过 Pull Request 贡献改进。

This branch contains the complete **XStreamPad 1.2.1c** release source for review by the XMouse maintainer and other developers. Thank you to **thedarkcr0w** for creating XMouse and welcoming contributions. This is a derivative product snapshot; individual improvements will be extracted into focused upstream PRs after discussion. It is not a proposal to replace the whole XMouse source tree.

| 入口 / Location | 用途 / Purpose |
| --- | --- |
| 本仓库 `main` | 保留 XMouse 上游基线，作为后续贡献起点 / Upstream baseline for future contributions |
| 本分支 `XStreamPad-完整源码` | XStreamPad 完整源码与审阅说明 / Complete derivative source and review notes |
| [XStreamPad 主仓库](https://github.com/Gordon-li-PCC/XStreamPad) | 软件介绍、问题反馈和发行版 / Product information, issues and releases |
| [1.2.1c 正式版](https://github.com/Gordon-li-PCC/XStreamPad/releases/tag/v1.2.1c) | Windows x64 运行包、完整源码 ZIP 和 SHA-256 校验 / Windows package, explicit source ZIP and checksums |

## 项目承诺 / Project commitments

XStreamPad（X流柄）基于 XMouse 衍生开发，面向 Windows，提供 Xbox 串流、键鼠映射手柄、Veyra 联动和中英文界面；可在软件设置中切换语言。

**软件公开、免费使用，不出售软件，不设置付费功能或付费解锁。** 赞助完全自愿，仅用于支持开发，与功能、使用权限及授权权益无关。免费使用不改变各组件原有许可证的条件。

这是我开始学习编程的第一个项目。我主要提出想法、功能需求和执行逻辑，使用 AI 工具辅助编码，再由我检查代码和进行测试验证。我会继续学习，并保持把有用工具免费分享给大家的初心。

XStreamPad is my first programming learning project. I provide ideas, requirements and execution logic, use AI tools to assist with coding, then review the code and test it. The software is publicly available and free to use, with no paid features or unlocks. Optional donations support development and grant no additional features or licensing rights. Chinese and English can be selected in Settings.

## 源码范围 / Source scope

本次同步基于 1.2.1c 发行源码快照，包含 Rust 主程序、Cargo.lock、测试、资源、构建与打包脚本、原生 PS 桥接、实际使用的第三方核心及本地修改、许可证和第三方说明。另保留主仓库已有的公开说明与截图；README 为本审阅分支更新。

The snapshot includes application code, locked dependencies, tests, build scripts, resources, the native PS bridge, the vendored core with local modifications, and license notices. Personal account configuration, console pairing data, logs, private signing keys and local build caches are excluded. This synchronization changes documentation and packaging only; it does not rebuild or modify application behavior.

## 建议审阅顺序 / Suggested review order

| 顺序 / Order | 改进 / Improvement | 代码与已有测试 / Code and existing tests |
| --- | --- | --- |
| 1 | 保存失败时保留编辑，阻止切换配置 / Keep pending edits and block profile switching after save failure | `src/app.rs`、`src/app_profile_tests.rs` |
| 2 | 配置导入副本与防覆盖新建 / Managed import copies and non-overwriting creation | `src/storage.rs`、`src/profile.rs`、`src/app_profile_tests.rs` |
| 3 | 一个输入同步触发多个手柄按键 / Synchronized controller combinations from one input | `src/profile.rs`、`src/mapper.rs`、`tests/combo_bindings.rs` |
| 4 | 左右修饰键、图层继承与键位提示一致性 / Sided modifiers and consistent effective bindings | `src/keys.rs`、`src/keyboard.rs`、`tests/binding_coverage.rs`、`tests/controls_legend.rs` |
| 5 | 全局与视角/瞄准 X/Y 灵敏度 / Global sensitivity and independent view/aim axes | `src/profile.rs`、`src/mapper.rs`、`tests/mouse_sensitivity.rs` |
| 6 | 独立图层快捷键、按键慢走、双击渐进油门 / Layer shortcuts, per-key slow sticks and analog ramp | `tests/layer_shortcuts.rs`、`tests/walk_bindings.rs`、`tests/throttle_ramp.rs` |
| 7 | 脱离 UI 的输入采集与发送调度 / Input capture and scheduling outside UI painting | `src/native_input.rs`、`src/input_timing.rs`、`src/stream.rs` |

这些是待讨论的候选，不代表上游已经接受。优先建议从第 1 项的小范围修复开始；后续 PR 应保留 XMouse 现有功能并适配其结构。XStreamPad 与当前 XMouse 在插件、画面增强及网络功能上已有差异，整棵源码不能直接替代上游。组合键、灵敏度等是对既有能力的扩展，不将继承代码描述为独立原创。

These are candidates for discussion, not accepted upstream changes. The profile-save fix is the suggested first small PR. Other changes need adaptation to XMouse's current structure and regression coverage. Input timing metrics cover local processing only and do not establish end-to-end console latency.

## 当前 PS 状态与许可 / Current PS status and licensing

当前源码通过 `xsp_ps.dll` 直接集成 PS 核心，**尚未改造成独立进程插件**。相关代码在 `src/ps.rs`、`src/ps_discovery.rs`、`src/app/ps.rs`、`native/ps_bridge/` 及 `third_party/chiaki-ng-core/`；部分音视频接口也服务于此路径。

PS 功能限定家庭局域网、电脑画面模式及手动开机，尚未完成真实 PS4/PS5 的连接、音视频和输入端到端验证。独立运行组件的改造列入下一版本计划，尚未实施。

继承应用保留 [CC BY-NC-SA 4.0](LICENSE)，PS 核心包含 AGPL 条款，其他第三方组件保留各自许可证，见 [第三方说明](THIRD_PARTY_NOTICES.md) 和 `licenses/`。**当前混合许可兼容性仍待确认。** 原作者对免费公开使用和贡献的支持，不被表述为所有第三方许可问题已解决；本次同步不修改或统一重新授予这些许可证。

The current PS implementation loads a native DLL and is not an independent-process plugin. The inherited application uses CC BY-NC-SA 4.0, while the PS core has AGPL terms; compatibility remains unresolved. Existing notices are retained. No completed PS refactor or real-console end-to-end validation is claimed. The PS core snapshot is `d713658fd038078afcac68fa33e5a0094e169de9`, including local adaptations.

## 编译提示 / Build notes

The Rust application requires Windows x64 MSVC, Rust/Cargo, Visual Studio C++ tools, the Windows SDK and CMake. See the detailed build section below. The PS DLL is built separately using C++23, CMake 3.24+ and vcpkg dependencies. `tools/build-ps-bridge.cmd` currently contains development-machine paths and an `X:` mapping; adapt them on another machine. It is not a portable one-command build of the complete application.

`assets/runtime/ViGEmClient.dll` and the ViGEmBus installer are included because existing `include_bytes!` references require them as build inputs. This publication verifies source file integrity; it does not represent a fresh build, test run or console validation. Some historical NOTICE/release-preparation text predates the current PS integration and publication status; use the scope and limitations above when reviewing this snapshot.

---

以下为软件使用与开发说明 / Product usage and development details follow.

## 快速开始

1. 从上方对应发行页面下载 Windows x64 ZIP，**完整解压**后运行 `XStreamPad.exe`。
2. 按自己使用的画面来源选择控制方式：

| 使用场景 | 连接方式 |
| --- | --- |
| 直接在电脑上看 Xbox 串流画面 | 使用 XStreamPad 的「串流直连」或「低延迟键鼠」，画面选择电脑模式 |
| 电视或 HDMI 采集卡显示画面 | 使用直连控制，在电视模式下启用「采集卡模式」 |
| 在 Veyra 中看 Xbox 串流画面 | 选择「Veyra 联动」，由 Veyra 建立串流连接 |

3. 选择键位配置，连接主机或启动映射。按 **F8** 启用或挂起映射，挂起后可释放键鼠并操作桌面。

Veyra 联动需要 **ViGEmBus 驱动**和软件目录中的 x64 `ViGEmClient.dll`。在 Veyra 中开启手柄、关闭其键鼠映射，并保持 Veyra 串流画面在前台；两款软件通常都以普通用户权限运行。详细步骤见 [Veyra 联动与采集卡说明](docs/VEYRA_AND_CAPTURE.zh-CN.md)。

首次微软授权若未自动打开浏览器，可手动访问软件提示的授权网址并输入设备代码。请勿分享账号令牌或自己的 `config/`。

升级前备份自己的配置，并从托盘正常退出旧版后再打开新版。1.1.0 使用自签名测试证书并带时间戳，Windows 仍可能显示发布者或信誉提示；详见 [签名说明](docs/SIGNING.zh-CN.md)。

## 1.1.0 相比 1.0.0 更新了什么

- **Veyra 联动**：将键鼠映射输出为本地虚拟 Xbox 手柄，由 Veyra 负责 Xbox 串流及手柄转发，避免两款软件各自建立串流会话时互相挤占。
- **采集卡模式**：在电视模式中保留 XStreamPad 直连控制，使用电视或采集软件查看 HDMI 画面；本软件不解码、显示或播放远程串流音视频。
- **内置互动教程**：首次打开自动显示；跳过或完成后记住状态，之后从首页**左下角「使用教程」**手动打开。支持离线查看，跳过登录也能打开。
- **单实例运行**：同一 Windows 会话中，重复启动或启动其他文件夹中的新版副本，会唤回已有窗口；最小化到托盘后再次打开也不会新增主程序实例。
- **版本信息统一为 1.1.0**：软件设置页及 Windows 文件版本保持一致。

Veyra 联动和采集卡控制链路已在此前预发行版中提供；互动教程及本次单实例完善随 1.1.0 一并整理。更多操作说明和验证范围见 [1.1.0 更新说明](docs/RELEASE_NOTES_1.1.0.zh-CN.md)。

## 开发缘起

开发这款软件，最初是为了解决我自己遇到的一个问题。在使用采集画面软件玩 Xbox 时，我发现开启其中的键鼠映射功能后，画面会被锁定在 30 帧，影响了游戏的流畅体验。

于是，我萌生了做一款适合自己使用的工具的想法：希望在保持画面流畅的同时，也能按照自己的习惯使用键盘和鼠标控制 Xbox。XStreamPad 就这样在原项目的基础上，经过不断调整和完善，逐渐成形。

这是我开始学习编程的第一个项目。我的初心是解决自己遇到的问题，并把有用的工具免费分享给其他人；今后也会继续保持这一初心。

开发过程中，主要由我提出想法、功能需求和执行逻辑，使用 AI 工具辅助编写代码，再由我检查生成的代码并进行测试验证，同时持续学习和理解实现。已有自动测试不能替代真实主机和游戏场景验证，测试功能会如实标注验证范围。

## 软件介绍

### 首页：选择主机，开始游玩

在首页选择 Xbox 主机和键位方案，按需要切换“串流直连”或“低延迟键鼠”，再启动连接。新版还提供“Veyra 联动”和电视模式下的“采集卡模式”，首页左下角可重新打开使用教程。

![XStreamPad 1.1.0 首页：Veyra 联动、采集卡模式及左下角使用教程入口](assets/screenshots/05-home-1.1.0-demo.png)

*1.1.0 首页截图使用演示主机与方案数据，不表示已连接真实 Xbox 或游戏。其余串流与 Keys 截图展示原有功能。*

### 互动教程：首次引导，需要时再打开

1.1.0 将互动教程内置到软件中，首次启动自动出现。教程中的登录、按键反馈均为演示，不会登录真实账号或发送手柄输入；可以随时跳过，之后在首页左下角手动打开。

![XStreamPad 1.1.0 内置中文互动教程首页](assets/screenshots/06-tutorial-1.1.0.png)

### 串流与键位表：随时查看，随时切换

游戏画面在独立窗口中显示，主控制页保留连接状态和常驻键位表。按 **F8** 可在启用映射与挂起映射之间切换；挂起后释放键鼠，方便回到桌面操作。按 **F7** 可显示或隐藏串流画面中的操作表，主控制页上的键位表仍可随时查看。

![XStreamPad 串流画面与主控制页：F8 挂起映射、常驻键位表和 F7 操作表](assets/screenshots/02-streaming-and-keymap-redacted.png)

### 映射反馈：看见每一次输入

启用映射后，主控制页显示手柄按键反馈，方便检查键鼠输入是否触发了预期的手柄动作。右侧键位表同时列出基础按键、摇杆移动、慢走和组合键，便于边操作边核对。

![XStreamPad 映射启用界面：手柄反馈与对应键位表](assets/screenshots/03-mapping-feedback-redacted.png)

### Keys 配置：按自己的习惯绑定

在可视化键盘和鼠标上选择按键，为它指定手柄动作；也可以查看当前图层中还没有绑定的手柄按键。支持鼠标侧键、滚轮、左右修饰键、手柄组合键，以及步行、载具等不同图层。

配置文件支持加载、保存和新建。外部配置加载到软件时会复制到专用目录，后续在软件里修改绑定，不会覆盖原始文件。

![XStreamPad Keys 配置页：键盘、鼠标、图层、配置管理与未绑定提示](assets/screenshots/04-keys.png)

## 主要功能

- **两种画面使用方式**：在电脑上串流游玩，或用电视显示画面、电脑发送键鼠控制。
- **自定义键鼠映射**：支持左右修饰键、鼠标侧键和滚轮，也能用一个按键触发多个手柄按键，例如 `V → L3 + R3`。
- **多图层布局**：为步行、载具等场景分别配置，支持按顺序切换或直接跳转到指定图层。
- **慢走与线性油门**：慢走可选择作用于左摇杆或右摇杆并设置开度；线性油门可调整起始开度和渐变时长。
- **分项灵敏度**：提供全局灵敏度，以及视角、瞄准各自的横向和纵向调整。
- **键位提示与反馈**：Keys 未绑定提示、主控制页常驻键位表、F7 操作表和手柄按键反馈。
- **独立输入处理**：键鼠采集与发送脱离界面刷新，减少界面操作对控制响应的影响。
- **配置与界面**：支持独立配置文件、中英文切换，以及跳过登录后的受限浏览。

## 编译（Windows x64）

以下步骤构建 1.2.1c 的 Rust 主程序。PS 功能还需要单独构建原生 DLL；本节说明两部分的构建要求。

1. 安装 Rust stable 的 **x86_64-pc-windows-msvc** 工具链。
2. 安装 Visual Studio 2022 Build Tools，勾选“使用 C++ 的桌面开发”和 Windows 10/11 SDK（需要 link.exe、cl.exe、rc.exe）。
3. 安装 CMake 并加入 PATH。首次构建需下载 Cargo.lock 锁定的依赖。
4. 在本项目根目录运行：

```powershell
$env:CMAKE_POLICY_VERSION_MINIMUM = '3.5'
cargo build --locked --release --bin xstreampad
cargo test --locked --release --all-targets -- --test-threads=1
```

程序输出为 `target/release/xstreampad.exe`；如果设置了 `CARGO_TARGET_DIR` 则在相应目录。首次运行默认将配置写入 Windows 用户配置目录；旁边放置 `portable.flag` 后改用 EXE 同目录的 `config`。

### PS 原生组件

当前 PS 实现由主程序加载 `xsp_ps.dll`，尚未改造成独立进程插件。构建入口为 [native/ps_bridge/CMakeLists.txt](native/ps_bridge/CMakeLists.txt)，使用 C++23、CMake 3.24 或更新版本及支持所需特性的 MSVC 工具链；本地构建记录使用 MSVC 14.52.37025。

- 协议核心源码在 [third_party/chiaki-ng-core](third_party/chiaki-ng-core)，版本为 `d713658fd038078afcac68fa33e5a0094e169de9`，包含本地适配修改。
- 原生依赖通过 vcpkg 获取 curl、OpenSSL 和 zlib，使用 `x64-windows-static-md-release` triplet；具体版本见 [依赖记录](licenses/ps/native-dependencies.json)。
- [tools/build-ps-bridge.cmd](tools/build-ps-bridge.cmd) 保留当前开发机的工具绝对路径和 `X:` 映射。其他电脑需要按实际安装位置调整路径并准备 vcpkg 依赖，不能直接将此脚本当成通用的一键构建入口。
- 构建后将 `xsp_ps.dll` 及其所需的 Visual C++ 运行库放到主程序旁。仅执行 `cargo build` 不会生成该 DLL。

[assets/runtime](assets/runtime) 中的 ViGEmClient DLL 和 ViGEmBus 安装程序是现有 `include_bytes!` 的构建资源，已随本次源码保留；安装驱动仍是运行时的独立操作。第三方组件保留各自许可。

源码快照中部分 NOTICE 和版本记录保留了早期准备时的描述；当前源码、发行状态和 PS 集成范围以本 README 为准。这次同步未修改程序实现，也未将许可兼容性标记为已解决。

Windows 原生输入线程集成测试会短暂创建窗口、改变焦点，需要在有桌面的本机单独执行：

```powershell
cargo test --locked --release --lib native_receiver_maps_while_owner_ui_is_blocked_and_restores_registration -- --ignored --nocapture --test-threads=1
```

其他被忽略的网络/环境测试不属于普通离线回归。无实际 Xbox 的自动测试使用模拟会话，不能代替真实串流和游戏测试。

## 支持与反馈

- **Discord**：https://discord.gg/YDK7jNjmV
- **国内 QQ 群**：**376397536**（洛圣都旅游局），可扫描下方入群码。
- **软件问题与功能建议**：https://github.com/Gordon-li-PCC/XStreamPad/issues

反馈时请提供软件版本、电脑/电视模式、问题现象和复现步骤。更多说明见 [支持与反馈](docs/SUPPORT.md)。

<img src="assets/support/qq-group.png" width="300" alt="QQ群 376397536 入群码">

## 自愿赞助

🙇‍感谢使用这款软件，如果软件实实在在的给你提供了帮助，自愿投喂🥰十分的感谢

赞助完全自愿，仅用于支持开发，不是购买授权，不解锁额外功能，也不改变软件的使用权限或授权权益。不赞助也可以免费使用全部已提供的功能。软件设置页中可点击二维码放大。

| 微信支付 | 支付宝 |
| --- | --- |
| <img src="assets/support/wechat-qr.png" width="220" alt="微信支付赞助二维码"> | <img src="assets/support/alipay-qr.png" width="220" alt="支付宝赞助二维码"> |

## 项目结构

| 路径 | 用途 |
| --- | --- |
| `src/` | 主程序和运行时逻辑 |
| `tests/` | 键位、灵敏度、图层、慢走等回归 |
| `examples/` | 方案导出、串流诊断、本地虚拟手柄检查 |
| `assets/` | 字体、手柄轮廓、品牌图片和 Windows 清单 |
| `tools/` | 编译打包、签名和许可收集脚本 |
| `licenses/` | 锁定依赖的许可证及清单 |
| `docs/` | 使用、签名和第三方许可说明 |

请勿提交个人 `config/`、`xbox-tokens.json`、日志、证书私钥或本机打包输出。`.gitignore` 已排除这些内容。

## 致谢原作者

特别感谢 **thedarkcr0w** 创作并分享了 [Xmouse](https://github.com/thedarkcr0w/Xmouse)。XStreamPad 是在 Xmouse 的基础上，结合我自己的使用需求逐步修改和完善而来的；原项目为这次开发提供了重要的起点。

感谢原作者投入的时间与精力，也感谢他愿意公开项目，让我有机会学习其实现，并在此基础上继续探索适合自己的 Xbox 串流与键鼠映射体验。

2026 年 12 月 10 日，原作者在 [XMouse #5 的公开回复](https://github.com/thedarkcr0w/Xmouse/issues/5#issuecomment-7571387416)中回应了我们的许可与衍生项目沟通，表达了让所有人免费使用的初衷，并欢迎我们通过 Pull Request 提交代码、翻译和功能改进。非常感谢他的理解与支持。

本仓库是 XMouse 的 Fork；XStreamPad 1.2.1c 完整源码已同步到 `XStreamPad-完整源码` 分支，供原作者及其他开发者审阅。后续将从上游基线整理适合的独立改进，再逐项提交 PR，由作者审阅并决定是否合并。本次源码同步本身没有创建或合并 PR。

继承的应用代码继续保留 [CC BY-NC-SA 4.0 许可证](LICENSE)和原作者署名，第三方代码、字体及资源分别遵守各自的许可，详见 [第三方说明](THIRD_PARTY_NOTICES.md)。本次 README 更新不修改这些许可证。

原项目地址：**[thedarkcr0w / Xmouse](https://github.com/thedarkcr0w/Xmouse)**

## 免责声明

Xbox 和游戏名称属于各自权利人。本项目与 Microsoft、Xbox 或游戏发行商无隶属或背书关系。
