# Must You Windows Rust UI 迁移版 v1.3.6

本发布为 Must You 的 Windows x64 Rust UI 迁移版本，并包含本轮 Android 外置启动器与公共存储授权适配。本轮按 Flutter `GameSourcePickerDialog`、`GameEntryEditorDialog`、`GameManager.upsertGame`、`GameLibraryTile` 与 `PlatformLauncherService` 对齐手动添加、卡片菜单和外置启动器流程；仍不代表“全量字节级迁移”已经完成。

## 发布内容

- 版本：1.3.6
- 平台：Windows x64
- 产物：gamelaucher_must_you.exe
- 大小：21682176 字节
- SHA-256：20e22412a1a0626a77e7e82fd0b579b7ff3b3f334236a19869d6ce9721b7d06f

## 本轮新增与修正

- 主页卡片菜单恢复为 Flutter `GameLibraryTile` 的三项顺序：“重命名”“设置封面”“删除”，移除此前的自造“编辑”项；补充触屏长按打开菜单（按住至少 500 毫秒且未移出卡片范围），Android 使用 `AppMenuPlatform::Android` 与 `AppMenuTrigger::LongPress`，桌面右键和键盘菜单保持可用。
- 手动添加流程按 Flutter 补齐为“游戏源选择 → 确认游戏信息 → upsert”：`GameSourcePickerUi::Selected` 不再直接入库，而是打开与 Flutter `GameEntryEditorDialog` 对齐的“确认游戏信息”对话框，使用共享 `AppMaterialDialog` 与 `AppAnchoredDropdown` 选择启动方式，支持重新选择封面、名称校验与条件输入（外置可执行文件路径、Android 包名），确认后按 Flutter `GameManager.upsertGame` 语义新增条目或更新已有路径的标题、引擎、封面与 `platformLaunchTarget`，并可清空启动目标回退应用内引擎。
- 外置启动器模型与路由：新增 `src/platform_launcher.rs`，移植 Flutter `PlatformLauncherService`、`ExternalLauncherCatalog`、`PlatformLaunchTarget`，覆盖桌面外置 EXE 与 Android PPSSPP、Winlator、GameHub、AzaharPlus、JoiPlay RPGM、其他 Android 应用等选项，保留必需插件/版本规则、包候选合并与降级提示；`GameEntry` 持久化 `platformLaunchTarget` 与 `resolved_runtime_path()`。
- Android 外置启动器传递：PPSSPP 且声明可接收目标时由共享宿主构造 `ACTION_VIEW` Intent，通过只读 `RustUiFileProvider` ContentProvider 附加 `content://<包名>.fileProvider/...` URI、`application/octet-stream` 类型、ClipData 与读权限；其他外置启动器只打开应用并显示“外置应用已打开，请在应用内选择游戏文件。”的降级文案。应用返回后顶部显示“外置应用已打开游戏。”。
- Android 所有文件访问授权：共享宿主新增 `rustUiHasAllFilesAccess` 与 `rustUiOpenAllFilesAccessSettings` 桥接；游戏源选择器在 Android 打开时检测授权，未授权会跳转系统“所有文件访问”设置页并显示“需要授予‘所有文件访问’权限；授权后返回并点按重试”，返回应用后自动刷新目录；运行组件页新增“所有文件访问”授权卡片，显示“已授权，可直接识别和启动公共存储中的游戏。”与“已授权/去授权”按钮状态。Android 源选择器根目录补充内部存储、SD 卡与存储设备。
- 共享 RustUI 宿主（本机路径依赖）同步新增 `RustUiFileProvider`、`RustUiActivity` 授权与 PPSSPP Intent 方法、AndroidManifest 的 provider、包可见性 `<queries>` 与 `MANAGE_EXTERNAL_STORAGE`，以及 `Package-NativeActivity.ps1` 的 provider authority 改写、FileProvider 编译与资产注入。

## 已验证

- 完整 Rust 测试：256 项通过，0 项失败，2 项既有网络集成测试忽略（`full-tests-v1.3.6.log`）。
- 主页测试 13 项通过，其中新增/更新覆盖：确认游戏信息对话框共享下拉框新增与 upsert 更新、清空启动目标、桌面外置 EXE 校验、长按菜单打开以及短按/移动取消（`home-ui-tests-v1.3.6.log`）。
- 受管 release 队列构建 v1.3.6 成功（`release-build-v1.3.6.log`）。
- 真实 Windows 窗口启动 v1.3.6 可执行文件后保持响应，窗口标题为 `Game Launcher`，正常关闭，退出码 0（`windows-launch-v1.3.6.json`）。
- Android x86_64 debug APK 编译、打包并安装到 `emulator-5554`（320x640、160dpi）；在未授权状态下从主页“添加游戏”真实拉起系统“所有文件访问”设置页，手动打开开关后返回，游戏文件选择器自动列出 `/storage/emulated/0`，进入 Download 选择 32 字节测试 ROM，选择 Wine 引擎后进入“确认游戏信息”，通过共享启动方式下拉框选择 PPSSPP 并添加，应用持久化 `platformLaunchTarget` 并打开元数据候选页。
- Android 主页真实触屏长按卡片打开菜单，菜单仅有“重命名”“设置封面”“删除”三项；点击启动后系统日志记录 `ACTION_VIEW` 指向 `content://org.gamelauncher.mustyou.fileProvider/storage/emulated/0/Download/mustyou-test.iso` 且 `pkg=org.ppsspp.ppsspp`，测试接收器读取到 URI、ClipData、`application/octet-stream` 类型、32 字节与 ROM 内容 `MUSTYOU-PPSSPP-ROM-TEST-20261226`；返回应用后顶部显示“外置应用已打开游戏。”。
- 运行组件页真实显示“所有文件访问”“已授权，可直接识别和启动公共存储中的游戏。”与“已授权”状态。证据文件：`android-host/v1.3.6-home-empty.xml`、`v1.3.6-permission-settings.png`、`v1.3.6-permission-settings.xml`、`v1.3.6-source-picker-root.png`、`v1.3.6-source-picker-root.xml`、`v1.3.6-entry-editor.xml`、`v1.3.6-entry-launcher-dropdown.xml`、`v1.3.6-entry-ppsspp-selected.xml`、`v1.3.6-home-after-add.xml`、`v1.3.6-touch-longpress-menu.png`、`v1.3.6-touch-longpress-menu.xml`、`v1.3.6-ppsspp-launch-notice.png`、`v1.3.6-ppsspp-launch-notice.xml`、`v1.3.6-ppsspp-received.txt`、`v1.3.6-ppsspp-logcat.txt`、`v1.3.6-added-library.json`、`v1.3.6-runtime-components-permission.png`、`v1.3.6-runtime-components-permission.xml`。

## 已知缺口

- KRKR Android 运行页尚未迁移，Android 完整宿主绑定仍有未完成项。
- 与 Flutter 基线的整应用原生分辨率逐页像素对照尚未完成，不能宣称全量字节级 UI 迁移完成。
- 非 Windows 屏幕翻译、OCR 路径尚未完整验证。
- 共享 RustUI 工作副本仍为 build 所需的本机路径依赖，未随本仓库一并发布或提交到独立远端；本轮新增的 `RustUiFileProvider`、授权与 PPSSPP Intent 宿主方法、AndroidManifest 配置与共享打包脚本参数只存在于该本机依赖。
