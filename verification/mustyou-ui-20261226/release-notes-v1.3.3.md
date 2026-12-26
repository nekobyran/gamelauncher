# Must You Windows Rust UI 迁移版 v1.3.3

本发布为 Must You 的 Windows x64 Rust UI 迁移版本，并包含本轮 Android 平台适配。它继续按 Flutter 源码与共享 RustUI 组件校正页面，仍不代表“全量字节级迁移”已经完成。

## 发布内容

- 版本：1.3.3
- 平台：Windows x64
- 产物：gamelaucher_must_you.exe
- 大小：21161984 字节
- SHA-256：53620c294c152431d401854d74a564e242d1abeced76181ddfc3ed2afeaeae0d

## 本轮修正

- Android 使用移动端布局与交互密度：新增 `DESKTOP_LAYOUT`、`DIALOG_PRESENTATION` 和共享 `pane_header_view`，恢复底部主导航，设置与弹窗按移动端展示。
- 修复 Android 完整设置页和 PC 引擎设置页只显示标题栏、内容空白的问题，页面宽度、标题高度和内容边距按平台计算。
- 共享 RustUI `WindowApp` 新增输入拦截钩子。设置页分类栏接入真实横向拖动与滚轮切换，窄屏下可滑到全部设置分类。
- Android `PcEngineFileService` 接入应用私有 `filesDir/prefix`。真实设备目录中可以浏览、创建、复制、移动、重命名和删除容器文件。
- 修复共享 Android 宿主 `PackageInfo.getLongVersionCode()` 在 SDK 35 Java 编译下的兼容问题。

## 已验证

- 完整 Rust 测试：237 项通过，0 项失败，2 项既有网络集成测试忽略。
- 受管 release 队列构建 v1.3.3 成功。
- 真实 Windows 窗口启动 v1.3.3 可执行文件后保持响应，窗口标题为 `Game Launcher`，正常关闭。
- Android x86_64 debug APK 在 `emulator-5554`（320x640、160dpi）安装并冷启动成功。
- Android 模拟器实际验证底部导航、完整设置页、横向滑动到末尾分类、PC 引擎设置页、真实目录浏览，以及通过界面创建目录后由文件系统确认生成。

## 已知缺口

- Android 完整宿主绑定仍未全部迁完，包括 Wine 容器备份/恢复/清理、运行组件安装、外置启动器目标传递与实际启动、KRKR Android 运行页。
- 与 Flutter 基线的整应用原生分辨率逐页像素对照尚未完成，不能宣称全量字节级 UI 迁移完成。
- 屏幕翻译、OCR 与非 Windows 路径尚未完整验证。
- 共享 RustUI 工作副本仍为 build 所需的本机路径依赖，未随本仓库一并发布或提交到独立远端。
