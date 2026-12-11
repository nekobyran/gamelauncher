# Touhu Vore 原生 Android 包的构建

原生包使用 [Ikemen GO 1.0.0 的 Android APK](https://github.com/ikemen-engine/Ikemen-GO/releases/tag/v1.0.0) 作为底包，保留官方 ARM64 引擎、SDL 和运行库。打包工具为衍生包分配独立包名。启动补丁将游戏目录改为本应用专属目录，由原有资源提取器写入，不请求所有文件访问权限。上游许可证随底包保留。

1. 用 `Patch-IkemenScopedStorage.py --apk <官方APK> --output <classes2.dex>` 生成启动补丁。此工具只适用于已核对的 1.0.0 底包。
2. 用 `Prepare-IkemenMugenAssets.py --game <MUGEN游戏目录> --apk <官方APK> --output <全量目录>` 生成角色和场景覆盖层。角色会得到独立的 `LifebarName`，选角时仍保留原来的招式说明。另行用 `--legacy-motif data/big/system.def --base-overlay <全量目录>` 生成中文主题覆盖层。
3. 用 `Prepare-IkemenMugenAssets.py --font-fix <全量目录>/font/mugen-vore-cute.ttf --output <字体修复目录>` 修正原合成字体的准备指令栈。构建版本 2 时，将修正后的同路径字体复制到全量覆盖层。此改动不替换字形或字体的许可证。
4. 将全量资产、中文主题、`resource/config/ikemen-native` 以及 `mugen-skill-showcase` 工程中 `project/ikemen-native-preview` 的运行时 `external` 树作为不重叠的覆盖目录。把这些目录写成 JSON 数组，交给 `Build-IkemenNativeApk.ps1 -OverlayList`，并传入 `-VersionCode 2`。应用签名使用 `GAMELAUCHER_PACKED_ANDROID_SIGNING_PROPERTIES` 指定的配置和进程环境里的口令。项目构建由共享低内存队列调用。
5. 已有相同包名的签名 APK 也可以作为输入，使用 `-ReviseExisting`、递增的 `-VersionCode` 以及仅含本次资源更新的覆盖目录。资源标记随版本变化，上游提取器在更新后重新加载随包分发的资源。

游戏逻辑维持每秒 60 次，普通对战的渲染目标是 120，并启用引擎的精灵位置插值。120 是配置目标，设备实测另记。[官方调度代码](https://github.com/ikemen-engine/Ikemen-GO/blob/v1.0.0/src/system.go#L4179-L4195)将菜单、回放和回滚对战维持在 60。旧 MUGEN 的 Wine 包可以独立安装，其专用 Windows 插件未装入原生包。
