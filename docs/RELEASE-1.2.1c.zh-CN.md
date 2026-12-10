# X流柄 1.2.1c 本地版本记录

日期：2026-12-09。1c 的含义为“新功能需要测试，未完整实装”。Cargo 内部版本为 1.2.1-c；Windows 文件版本、产品版本及新功能引导显示 1.2.1c，Windows 数字版本和清单为 1.2.1.0。

此副本来自 X流柄—P-X双平台测试。版本整理只修改版本元数据、引导标题及许可证记录，不新增或删除运行功能。

## 当前功能范围

- Xbox 串流、键鼠映射、正常窗口和后台运行修正，以及启用映射时自动切到 Veyra 的修正。
- 新功能引导保留历史版本介绍；映射时隐藏鼠标，电视模式未选采集卡时使用仅当前会话生效的独立选项。
- PSN 登录、局域网搜索、手动 IP 与配对码、独立串流画面和音频及键鼠映射的测试实现。仅家庭局域网、电脑画面模式，需要手动开机。没有真实 PS 主机连接、图像、声音或延迟实测结论。
- Veyra 内置手柄映射信号拦截尚未实现，继续保留待讨论状态。

## 构建与副本

Rust 使用 Cargo.lock 锁定的依赖；Windows x64 MSVC。Rust 构建需要 Rust MSVC 工具链、Visual Studio C++、Windows SDK 和 CMake；执行 cargo build --locked --release --bin xstreampad。老版 Opus CMake 可能需要环境变量 CMAKE_POLICY_VERSION_MINIMUM=3.5。

PS 原生 DLL 源码在 native/ps_bridge，唯一使用的协议核心为 third_party/chiaki-ng-core（d713658fd038078afcac68fa33e5a0094e169de9），本地修改直接保存在快照内。未使用的旧 third_party/chiaki-ng 不属于此代码副本的构建输入；旧树仍保留在测试开发目录。

native/ps_bridge/CMakeLists.txt 需 C++23，当前构建为 MSVC 14.52.37025。通过 vcpkg 8d42d865f07c24ce1bede4390e6b023fb5119799 获取 curl、OpenSSL、zlib，使用 x64-windows-static-md-release triplet；详细版本见 licenses/ps/native-dependencies.json。tools/build-ps-bridge.cmd 记录开发机的 ASCII subst 驱动器与工具路径，在其他机器需调整这些路径，先执行 vcpkg bootstrap 并安装对应依赖，再运行 CMake/Ninja。Rust 主程序在运行时加载 xsp_ps.dll；三项 Visual C++ 运行库 DLL 随本地程序副本提供。

代码副本不含 target、Git 内部文件、个人配置、签名证书或私钥。程序及 ZIP 均不含个人 config。ZIP 不含 使用说明.md、签名说明.md、Veyra与采集卡说明.md；保留 LICENSE、NOTICE.md、THIRD_PARTY_NOTICES.md 和依赖许可证。

## 发布状态

仅完成本地备份和发行包准备，尚未上传 GitHub。继承代码 CC BY-NC-SA 4.0 与当前直接集成的 AGPL PS 核心之间的公开发行许可问题尚未解决，原许可证不作擅自改写。用户确认没有额外授权；本地核查记录在 正式版/项目资料/1.2.1c发布准备/许可证核查.md。
