# Must You 1.3.7

## 选择下载

| 使用场景 | 下载文件 |
| --- | --- |
| 在 Windows x64 上管理游戏或打包 | 解压 `MustYou-1.3.7-windows-x64.zip`，保留旁边的 `packaging-shell` 目录，启动 `gamelaucher_must_you.exe` |
| 在 Android ARM64 上使用 | 安装 `MustYou-1.3.7-android-arm64-v8a.apk`。应用标识为 `org.gamelauncher.mustyou` |
| 查看和构建对应源码 | 下载 `MustYou-1.3.7-corresponding-source.zip`，从其中的 README 开始。GitHub 自动生成的仓库压缩包不含全部外部依赖 |

## 运行环境

Windows 使用 [Microsoft Visual C++ x64 运行库](https://learn.microsoft.com/zh-cn/cpp/windows/latest-supported-vc-redist?view=msvc-170)。Android 发行包面向原生 ARM64 设备。两台 x86_64 模拟器通过指令转译运行 ARM64 候选版时，在连接 Java 虚拟机时退出。Android 界面和 KAG 交互使用原生 x86_64 验收构建，不代表转译环境可用。

## 打包与运行

- 两端提供 Wine 和 KRKR 两个 ARM64 空模板。选择自己的游戏、入口、应用标识、图标和运行设置后生成独立 APK。Android 使用设备密钥库签名。Windows 可指定自己的签名配置。
- 打包时直接复制无需修改的条目，保留原有运行代码。游戏内容按清单引用相同的文件。应用标识、资源、图标、运行参数、解释器路径与签名可能因导出配置改变。
- 对 ARM64 glibc 模板的包名增加长度提示，避免安装后 Wine 无法创建工作目录。使用 [KRKR 1.2.0](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0) 在独立进程里运行游戏，结束会话时保留游戏库。
- 恢复游戏源选择、打包编辑、打包任务、资源与设置页面的导航和操作。调整小屏下的字段、滑块、分页、整行入口与输入法行为。资源页的远端图片按显示宽度解码，减少反复加载造成的内存占用。

## 核验范围

- 本地 ARM64 直装案例已在 Android 手机上完成安装和冷启动。3,270 个游戏文件合计 3,322,795,756 字节，逐文件读取时无字节差异。249 个重复文件通过清单引用还原。本版空模板有 1,857 个条目的原始压缩数据未变，包括全部 9 个 DEX。
- 与更早的直装版比较，1,870 个共有的非游戏条目中有 1,851 个压缩数据相同。其余 19 个条目涉及资源、代码、配置和原生库等，完整 APK 有差异。同一快捷菜单状态下，右侧 1,170 × 1,236 区域的 1,446,120 个像素全部相同，整屏像素相同率 99.03496%。
- Android 设备端已用独立小型程序验证空壳导出、设备签名和打开系统安装器。中、英、日、韩四套本地文字识别模型与系统凭据保存均通过了对应验收。Windows 已用本地图像验证 RIFE 插帧和 Real-ESRGAN 放大，两套工具需要另行安装。
- Android 12 模拟器的 KAG 示例已经分别通过 GLES 和 Vulkan 从标题菜单进入正文。两次退出均只结束游戏进程，游戏库进程保持不变。
- BRQ-AN00 真机已安装 ARM64 正式版并冷启动，耗时 813 毫秒，游戏库首页六项入口可见。未授予所有文件访问权限，真机未做游戏导入。

## 与原版界面的对照

| 平台 | 原始尺寸 | 页面数 | 整屏像素相同率 | 严格相同的控件边界 | 打包编辑页像素相同率 | 打包页边界 |
| --- | --- | --- | --- | --- | --- | --- |
| Windows | 1280 × 820 | 23 | 97.03553% | 87 / 91 | 96.79983% | 13 / 13 |
| Android | 320 × 640 | 23 | 92.93253% | 175 / 175 | 93.36523% | 7 / 7 |

每个像素的红、绿、蓝和透明度四个通道都相同才计入。整屏结果包含状态栏时间和网络封面。控件只统计两端可唯一配对的项目，分别比较左边、上边、宽度和高度。Windows 按最近整数计算时，有 90 处边界相同，未取整时的最大单项差值为 0.915 像素。

仍有文字、描边、抗锯齿、系统状态栏与图片采样差异。整屏逐字节相同的页面为 0 / 46，尚未达到全量字节一致。安卓界面对照使用同一台 Android 12 模拟器的原生画面，设备安装和游戏运行另行记录。详见[逐页数据](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.7/verification/mustyou-ui-20261226/alignment-v1.3.7.json)与[成品核对](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.7/verification/mustyou-ui-20261226/release-composition-v1.3.7.json)。

## 源码与许可

[项目说明](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.7/project/gamelaucher_must_you/README.md)列出模板、签名、渲染库与构建参数。组合应用按 AGPL-3.0-only 分发。源码附件收录本次构建使用的 RustUI 模块、Box64 源码及补丁、GameNative 构建所需文件和许可证。原生引擎的[对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/download/v1.2.0/KrKr2-Next-Android-1.2.0-source.zip)随引擎单独发布。独立组件沿用各自的许可。

发布附件不含用户游戏、自带游戏的安装包、签名密钥或个人配置。
