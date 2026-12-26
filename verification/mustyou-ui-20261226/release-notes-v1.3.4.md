# Must You Windows Rust UI 迁移版 v1.3.4

本发布为 Must You 的 Windows x64 Rust UI 迁移版本，并包含本轮 Android 平台适配。本轮补齐 Android 上的 Wine 容器备份、事务恢复与清理，仍不代表“全量字节级迁移”已经完成。

## 发布内容

- 版本：1.3.4
- 平台：Windows x64
- 产物：gamelaucher_must_you.exe
- 大小：21377536 字节
- SHA-256：cd7572f5101d604a4a5430e3e50be07449ab5decb7297e9218343ae600fdd25f

## 本轮新增与修正

- 新增 `PcEngineMaintenanceService`（`src/pc_engine_maintenance.rs`）。备份把 prefix 写成顶层为 `prefix/` 的真实 ZIP，先写 `.partial` 再提交；恢复支持 ZIP 与目录，完整校验 `drive_c` 与 Wine 注册表后暂存并事务替换，失败回滚；清除删除应用私有 prefix 并返回删除条目数；统一执行 100000 文件与 8 GiB 上限，拒绝路径穿越与符号链接。
- `PcEngineFileService` 抽出 `platform_container_root`，并新增默认备份目录：Android 使用 `externalFilesDir/pc-engine-backups`，其他平台使用容器根旁的 `pc-engine-backups`。
- Android 宿主新增 SAF 恢复来源选择（ZIP 走 `ACTION_OPEN_DOCUMENT`，目录走 `ACTION_OPEN_DOCUMENT_TREE`），后台复制到应用缓存并限额；确认弹窗取消或恢复结束后清理应用缓存内的副本，不删除用户原文件；下一次选择前清扫残留缓存条目。
- 设置页“备份”分类的“立即备份 Wine 容器”“从备份恢复 Wine 容器”和“PC 引擎文件”分类的“清除 Wine 容器数据”接入真实后台任务与确认弹窗，状态消息、上次备份时间与备份目录由真实结果更新。

## 已验证

- 完整 Rust 测试：240 项通过，0 项失败，2 项既有网络集成测试忽略（`full-tests-v1.3.4.log`）。
- 容器维护定向单测 3 项通过（`maintenance-tests.log`）。
- 受管 release 队列构建 v1.3.4 成功（`release-build-v1.3.4.log`）。
- 真实 Windows 窗口启动 v1.3.4 可执行文件后保持响应，窗口标题为 `Game Launcher`，正常关闭（`windows-launch-v1.3.4.json`）。
- Android x86_64 debug APK 编译、打包并安装到 `emulator-5554`（320x640、160dpi）。
- Android 模拟器真实界面验收：备份生成 ZIP 并更新备份状态；经系统文件选择器恢复 ZIP 后 `save.txt`、`system.reg` 恢复且测试新增的 `extra.txt` 被替换删除；清除容器后私有 `prefix` 被删除；取消确认与恢复完成后应用缓存副本均被清理。

## 已知缺口

- Android 完整宿主绑定仍未全部迁完：Wine 运行组件清单与安装移除、外置启动器目标传递与实际启动、KRKR Android 运行页。
- 与 Flutter 基线的整应用原生分辨率逐页像素对照尚未完成，不能宣称全量字节级 UI 迁移完成。
- 屏幕翻译、OCR 与非 Windows 路径尚未完整验证。
- 共享 RustUI 工作副本仍为 build 所需的本机路径依赖，未随本仓库一并发布或提交到独立远端。
