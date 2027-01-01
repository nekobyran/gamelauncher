# Must You 版 Game Launcher

本目录包含 RustUI 应用。启动器和直装包是两个独立的 Android 应用。导出时保留打包壳的可执行代码和离线运行环境，按用户选择替换游戏、应用标识、图标及运行参数。

## 第一次打开

「首次开始设置」会勾选当前设备支持的可下载引擎。选择「暂不下载」会记住决定，之后可从设置中的「运行组件」安装。用系统返回键离开不会记住决定，下次启动仍会询问。选择「进入主界面并后台下载」后，启动器会在运行期间依次处理所选任务。打包壳按打包目标选择，不参与全选。

Android 的「去授权」打开系统文件访问设置。跳过下载无需授权。Android 13 及以上在确认下载时可请求通知权限，拒绝不影响应用内下载。「外观」中的 Material You 使用系统动态配色，关闭后可选预设配色。

## 导航与设置

主导航使用 `AppAdaptiveNavigationView` 的页面栈。切换时旧页和新页一起绘制，只有新页接收操作。在「设置」的「外观」中，可以分别选择主导航与顶层页面的动画。切换后没有渐隐时，先确认「减少动画」已关闭。

标准设置页面 1 用 `AppAdaptiveMasterDetailController` 管理分类和详情。Windows 宽屏可拖动分隔条，右侧内容通过 `AppLocalPageSwitcher` 渐隐。窄屏先显示分类，选中后进入详情。返回时保留列表位置。设置行、开关和滑块来自共享 FlutterDesign 组件。

## 选择打包壳

Windows 读取程序旁的 `packaging-shell` 目录。Android 从启动器的同名资源目录提取模板到应用私有目录。两端均可读取已安装的组件。按目标 ABI 选择模板，不能把 x86_64 模拟器的引擎库放入 ARM64 直装包。

| 文件 | 用途 |
| --- | --- |
| `wine-android-shell-arm64-v8a.apk` | GameNative 的空游戏模板，直启 Windows EXE |
| `krkr-android-shell-arm64-v8a.apk` | Flutter 基础应用。KRKR 需要额外的引擎库，网页游戏可用同一应用里的 WebView |
| `krkr/arm64-v8a/` | Windows 发行包内的 KRKR 原生库。Android 从与目标架构相同的应用原生库目录读取 |

Wine 模板内须包含 `launcher-owned-template.json` 和零游戏文件的清单。普通 APK、已装入游戏的 APK 和旧版通用 Flutter 壳都不能代替它。ARM64 glibc 模板使用 Wine 9.2、Box64、VirGL 和 WineD3D。解释器路径随包名写入 Box64 的 ELF 解释器段。

ARM64 glibc 的 Wine 9.2 还会在首次启动时替换 Wine 服务和网络组件中的私有目录路径。原目录片段 `com.winlator/files/rootfs/tmp` 只能容纳 29 个 ASCII 字符。超过该长度的包名可能通过 Android 安装，但 Wine 服务无法创建工作目录。编辑器在原有 `org.gamelauncher.pw` 前缀后直接附加 10 位标题摘要，保留完整的识别后缀。手填包名超长时会提示修改。其他 Wine 运行环境沿用各自的包名限制。

## 导出

编辑器和 Windows 命令行共用参数校验、请求记录与打包任务。命令行入口为 `gamelaucher_must_you.exe --package-game <编辑器结果.json>`。输入采用 `PackageGameEditorResult` 结构，不能传入脚本或自定义命令。

| 字段 | 说明 |
| --- | --- |
| `sourcePath`、`packagePath` | 用户选择的来源和实际打包目录。压缩包需先解压到独立目录 |
| `engine`、`startFile` | 手动选择的引擎标识和目录内相对路径。Wine 要求明确的 EXE |
| `targetPlatform`、`selectedAndroidAbis` | Android 直装使用 `android` 和仅含一个 ABI 的数组 |
| `customization` | 应用包名、标题、图标、版本、SDK 和可选的虚拟按键方案 |
| `runtimeSettings` | 本次打包的运行参数。显式语言优先于环境变量和文件名推断 |

Windows 使用 Android SDK 构建工具完成对齐与签名。正式导出使用 `command/longterm/Export-MustYouAndroidGame.ps1` 传递签名配置。未指定正式签名时仅用于开发调试。不在参数 JSON 中保存密钥或口令。Android 使用设备密钥库签名，保存到下载目录下的 `GameLaucherPackages`，再请求系统安装器打开文件。

直装包与空壳的 `-SigningProperties` 文件指定 `storeFile` 和 `keyAlias`。口令由构建进程的环境变量 `GAMELAUCHER_PACKED_ANDROID_KEYSTORE_PASSWORD` 和 `GAMELAUCHER_PACKED_ANDROID_KEY_PASSWORD` 提供。自定义变量名时在该文件中填写 `storePasswordEnv` 和 `keyPasswordEnv`。直装构建不会读取启动器的签名文件。

## 构建和核验

源码附件中的 `gamelaucher`、`material-design` 和 `Gamelauncher-engine-box64` 位于同一目录。请完整解压，保留这一层级。启动器通过 Cargo 和 Android 构建入口直接使用共享工作区 `material-design/project/rustui-rust`，本机构建不复制框架。源码附件只收录实际依赖的框架模块及其资源和许可。

从 GitHub 下载时，请选同版发行页的 `corresponding-source.zip` 附件。仓库自动生成的 Source code 压缩包不含共享工作区。

本应用开启 `flutter-reference`，以保留原版打包弹窗、导航、输入框、字体和图片采样行为。共享框架的其他应用默认不启用这个选项。

只编译启动器时，可直接复用 Windows 发行压缩包里的 `packaging-shell` 目录。签名文件和游戏需要自行提供。

Android 构建入口支持用 `-JavaHome` 指定 JDK 21 的根目录，用 `-GradleExecutable` 指定 Gradle 8.14 的 `bin/gradle.bat`。省略时使用工程的 JDK 21 路径和 Gradle Wrapper 缓存。Rust 构建使用离线模式，首次构建前需先按锁文件获取依赖。

Android 使用独立的 Gradle 8.14 和 Android Gradle Plugin 8.11.1 模块构建 NativeActivity。启动器与 Flutter 共用 `ScreenTranslationLocalOcr.java`，使用 [ML Kit 文字识别](https://developers.google.com/ml-kit/vision/text-recognition/v2/android) 的四组随包模型。识别在设备执行，翻译服务收到的内容由所选模式决定。Android 通过 [Android Keystore](https://developer.android.com/privacy-and-security/keystore) 保存加密密钥，各翻译配置的凭据只以密文写入应用私有目录。Windows 仍使用 DPAPI。

在完整的 GameLauncher 工作区内通过 CodexMax 构建队列运行 `command/longterm` 下的入口。构建需要 RustUI、共享 Rust 核心、Flutter 资源及对应 SDK。Windows 图形桥使用原工程的运行时图形管线。Android 宿主使用 RustUI 的 NativeActivity、Android NDK 和 Android SDK 中的 apksig。

1. `Build-MustYouWineShell.ps1` 从 GameNative 源码、`-Box64Executable` 与 `-RuntimeDirectory` 指定的离线运行环境构建空壳。传入 `-TemplateExecutable` 指向独立目录里的有效 Windows 测试程序。打包器只用它校验入口，模板不收录这个程序或目录中的文件。
2. `Build-GameLauncherMustYou.ps1` 和 `Build-MustYouAndroid.ps1` 均接受 `-ShellDirectory` 和 `-EngineDirectory`。原生库目录以 ABI 命名，在 Windows 发布包里必须匹配目标壳，在 Android 上还须匹配宿主架构。
3. `Compare-MustYouPackedApk.py` 接受 `--shell`、`--apk`、`--game` 与 `--package`。它逐文件还原去重引用，逐字节比较游戏原文件、壳内原始压缩数据，并核对资源表和 Box64 的变更范围。可另传 `--profile` 与 `--reference` 比较按键方案和旧包实际使用的设置。旧包对照还会列出新增、移除和内容改变的条目，区分仅压缩方式不同与解压后内容不同的情况。

壳和直装包的 ZIP 目录、签名与业务清单会变化。逐条目的相等结果不代表整个 APK 二进制相同，也不代替真机运行验收。

## 复现界面构建

两端共用 `src/lib.rs` 中的启动配置。默认使用 RustUI 的 CPU 渲染器。为构建脚本传入 `-SkiaArchive` 时启用 `flutter-skia`，归档必须匹配目标架构。该选项只切换界面绘制，不改游戏画面、运行参数、安卓打包模板或用户文件。

| 环境 | 编译输入 |
| --- | --- |
| Windows x64 | [rust-skia 0.153.2 官方预编译归档](https://github.com/rust-skia/skia-binaries/releases/tag/0.153.2)，架构为 `x86_64-pc-windows-msvc`，功能后缀为 `ganesh-gl-jpegd-jpege-pdf` |
| Android | [rust-skia 的预编译归档](https://github.com/rust-skia/skia-binaries/releases/tag/0.153.2)，文件名中架构为 `aarch64-linux-android` 或 `x86_64-linux-android`，功能后缀为 `ganesh-gl-jpegd-jpege-pdf` |

Windows 正式版的 Skia 和 C++ 图形桥统一使用 MSVC 动态运行库。系统如缺少 MSVCP140 或 VCRUNTIME140，请安装微软提供的 [Visual C++ x64 运行库](https://learn.microsoft.com/zh-cn/cpp/windows/latest-supported-vc-redist?view=msvc-170)。不使用 Skia 的构建仍可选择原有的静态链接配置。

在 Windows 工作区从源码编译时，进入 `project/gamelaucher_must_you`，通过构建队列运行 `codexmax.exe build cargo.exe build --locked --release --features flutter-skia`。不提供本地归档时，rust-skia 按上游方式获取或编译匹配的原生库。无须切换渲染器时省略 `--features flutter-skia`。本项目的正式构建使用离线缓存。

界面对照使用同一套空资料、浅色主题、关闭动画的设置。原版和迁移版的客户区尺寸必须一致。按解码后的 RGBA8 比较，字节差异为零才表示该张界面完全一致。控件坐标另行记录，不以坐标相同推断字形或颜色相同。

资源目录缩略图沿用 Flutter 的 [图片解码顺序](https://github.com/flutter/flutter/blob/master/engine/src/flutter/lib/ui/painting/image_decoder_skia.cc) 和 [居中裁切规则](https://github.com/flutter/flutter/blob/master/packages/flutter/lib/src/painting/decoration_image.dart)。使用 Skia 时，指定缓存宽度的 JPEG 先按显示宽度解码，再从图像中心取景。对照中保留远端封面加载差异，不把网络加载失败当作相同画面。

## 运行组件与本地文件

导入本地组件时依次选择 `runtime-component-manifest.json` 和对应文件。安装器验证组件标识、运行接口、平台、架构和长度。清单声明 SHA-256 时，还会在复制过程中核对文件摘要。只有验证与暂存都成功后才替换旧版本。

Windows x64 的 RIFE 和 Real-ESRGAN 功能使用官方 ncnn Vulkan 套件。应用会核对目录中指定的程序、运行库和权重文件，将匹配的文件放入独立目录运行。RIFE 要求两帧尺寸相同、内容不同。Real-ESRGAN 输出两倍宽高的图像。两者都不会覆盖已有的输出文件。这些套件由用户选择下载或导入，未随启动器分发。

Android 的 KRKR 会话使用单独的非导出运行窗口。原生引擎结束后不支持在同一进程重新初始化，因此每次退出游戏时只结束该会话，游戏库仍留在主进程。本版随附 [KRKR 1.2.0](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0) 的 ARM64 库。GLES 从引擎的离屏画布读取已绘制的帧，Vulkan 通过 Android 的 ImageReader 接收窗口画面。两种方式都以包含黑边的完整画布换算触摸位置。

屏幕翻译与 AI 工作台分别使用独立的系统密钥库条目。Windows 使用 DPAPI。

## 组件来源

本地构建直接引用相邻的 `material-design/project/rustui-rust`。从发布页下载对应源码并解压后保留同级目录结构。首次设置沿用原版 `RuntimeComponentsPage` 的选项和下载规则。Android 动态色参考 [dynamic_color 1.9.0](https://pub.dev/packages/dynamic_color/versions/1.9.0) 和 [Material Color Utilities](https://github.com/material-foundation/material-color-utilities) 的色调映射，使用系统色板设置主色、容器、文字和轮廓。

本版链接 `gamelaucher_core`，按仓库的 [AGPL-3.0-only](../../LICENSE) 分发。[共享核心的第三方声明](../../resource/code/launcher-core-rust/THIRD_PARTY_NOTICES.md) 记录了 SearchGal 移植的来源。Windows 构建目录和 Android 应用资源中均提供许可全文及归属声明。

ZIP 条目复制使用 [zip-rs](https://github.com/zip-rs/zip2)，EXE 图标解析使用 [editpe](https://github.com/Systemcluster/editpe)，设备签名使用 [Android apksig](https://android.googlesource.com/platform/tools/apksig/)。许可文本见 [APK-NOTICES.txt](assets/APK-NOTICES.txt)。Wine 模板基于 [GameNative](https://github.com/utkarshdalal/GameNative)，模板附带的程序与各运行组件分别适用其原始许可。
