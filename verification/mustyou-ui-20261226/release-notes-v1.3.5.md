# Must You Windows Rust UI 迁移版 v1.3.5

本发布为 Must You 的 Windows x64 Rust UI 迁移版本，并包含本轮 Android 平台适配。本轮按 Flutter `WindowsContainerMaintenance.kt` 与 `PcEngineAssetCatalog` 补齐 Android Wine 随包运行组件的校验、安装与移除，以及 PC 引擎文件页的真实构件清单，仍不代表“全量字节级迁移”已经完成。

## 发布内容

- 版本：1.3.5
- 平台：Windows x64
- 产物：gamelaucher_must_you.exe
- 大小：21615616 字节
- SHA-256：35be63e77b8667ac02a3e5f7b31db26059cbeb7a989d2425da332b98dd83c20e

## 本轮新增与修正

- 新增 `pc_engine_asset_catalog` 模块，移植 Flutter `PcEngineAssetCatalog` 对 `native-wine-engine.json` 与 `wine-android-abi-assets.json` 的解析，显示固件、兼容层、转译器、GPU 驱动、DXVK、VKD3D 各项的版本、大小、状态与真实明细。缺少当前构件启动证明的载荷保持“需运行验证”，未提供的保持“未安装”。
- `PcEngineMaintenanceService` 新增 `load_asset_catalog`、`list_runtime_components`、`install_runtime_component`、`remove_runtime_component`，按 Flutter `WindowsContainerMaintenance.kt` 读取 `pc-engine-components.json`，逐文件校验随包资产 SHA-256，按容器内目标文件给出可安装、已校验安装、冲突、不可用等真实状态。安装先写临时文件并校验哈希，再原子改名，失败时回滚已创建文件；移除只删除清单拥有且哈希仍一致的文件并清理空父目录。
- Android 宿主新增 APK 资产读取 `rustUiReadAsset`（Rust 侧 `android_host::read_asset`）。共享打包脚本 `Package-NativeActivity.ps1` 新增 `-AssetsDirectory` 参数，将资产以规范路径注入 APK。新增 `command/longterm/Stage-MustYouAndroidAssets.ps1`，从 Flutter 工程暂存 3 份清单及清单引用的随包资产到 `flutter_assets/...` 并核对哈希。
- 设置页“运行组件”分类接入真实加载、校验失败重试、安装与移除确认弹窗、操作结果消息和“N 个已校验 · M 个可安装”汇总；“PC 引擎文件”分类显示真实清单条目、状态、大小、ABI 与清单生成时间。桌面宿主没有 Android 组件安装后端时显示真实不可用原因，不伪装可安装。

## 已验证

- 完整 Rust 测试：246 项通过，0 项失败，2 项既有网络集成测试忽略（`full-tests-v1.3.5.log`）。
- 组件与清单定向测试 24 项通过，其中新增 6 项覆盖真实 prefix 的列表、安装、移除、目标冲突与已修改文件拒绝删除、篡改载荷拒绝、嵌入清单目录解析（`components-tests.log`）。
- 受管 release 队列构建 v1.3.5 成功（`release-build-v1.3.5.log`）。
- 真实 Windows 窗口启动 v1.3.5 可执行文件后保持响应，窗口标题为 `Game Launcher`，正常关闭（`windows-launch-v1.3.5.json`）。
- Android x86_64 debug APK（含随包资产）编译、打包并安装到 `emulator-5554`（320x640、160dpi）。
- Android 模拟器真实界面验收：组件页显示“0 个已校验 · 1 个可安装”；Wine Mono 等未随包组件显示“不可用 · 当前安装包未提供此组件，操作已禁用”，中日韩字体显示“随包可安装 · 组件随包可用，可安装到当前 Wine 容器”；点击安装后显示“中日韩字体安装完成 · 1 个文件”，汇总变“1 个已校验 · 0 个可安装”，详情为“已校验安装 · 随包文件与容器内文件 SHA-256 校验一致”，设备私有 `prefix/drive_c/windows/Fonts/UmeGothicO5.ttf` 为 4242092 字节且 SHA-256 为 `0bf901a96e9481c80e562d738d98ad66ee07eb4ac81007fca3e227ed8ad98a61`，与清单一致；点击已安装组件弹出“移除 中日韩字体？”确认，确认后显示“中日韩字体移除完成 · 1 个文件”，汇总回到“0 个已校验 · 1 个可安装”，目标文件与空的 `Fonts`、`windows` 目录被删除，`drive_c/game` 保留。
- “PC 引擎文件”分类显示真实清单：汇总“x86_64 待验证”，固件“仅配置清单 · — / schema 3”，兼容层“Wine 11.11 / 需运行验证 · 206.5 MB / 11.11”，转译器、GPU、DXVK、VKD3D 对应状态与明细，清单生成时间“2026-10-11 08:48:40 +08:00”与“ABI x86_64 · 已验证 ABI：无”。
- 证据文件：`android-host/v1.3.5-components-ready.png`、`v1.3.5-components-ready.xml`、`v1.3.5-components-installed.png`、`v1.3.5-components-installed.xml`、`v1.3.5-components-remove-confirm.png`、`v1.3.5-components-remove-confirm.xml`、`v1.3.5-components-removed.png`、`v1.3.5-components-removed.xml`、`v1.3.5-catalog-top.png`、`v1.3.5-catalog-top.xml`、`v1.3.5-catalog-bottom.png`、`v1.3.5-catalog-bottom.xml`、`v1.3.5-catalog-end.png`、`v1.3.5-catalog-end.xml`。

## 已知缺口

- Android 完整宿主绑定仍有未完成项：外置启动器目标传递与实际启动、KRKR Android 运行页。
- 与 Flutter 基线的整应用原生分辨率逐页像素对照尚未完成，不能宣称全量字节级 UI 迁移完成。
- 屏幕翻译、OCR 与非 Windows 路径尚未完整验证。
- 共享 RustUI 工作副本仍为 build 所需的本机路径依赖，未随本仓库一并发布或提交到独立远端；本轮新增的 Android 宿主资产读取与共享打包脚本资产注入参数也只存在于该本机依赖。
