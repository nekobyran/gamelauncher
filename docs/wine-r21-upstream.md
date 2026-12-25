# Touhu Vore Wine r21：Box64 完整上游快照升级

日期：2026-12-25 至 2026-12-26。

## 已完成

- Box64 源码树从 r20 的 `c1e220fd` 完整替换为上游 `1ae1ea7e1b17f6a82cfafd98f76ec03537239476`，覆盖 c1e220fd 之后的 50 个上游提交、176 个上游文件变化，不保留旧实现片段。
- 升级内容包含 `SMSW`、x87 FIP 解码、ELF 符号版本查找、TLS 栈与指针保护、硬件断点处理、cpuid/MAXCPU、多范围禁用翻译、PIE/WOA 辅助路径，以及 ARM64 反编译器注释清理等。对当前 Linux ARM64 glibc 路径直接有用的是解释器、ELF、TLS 和通用 ARM64 代码修复。
- 保留三项 Android glibc 补丁，包括直接 `mprotect` 系统调用、SELinux `PROT_EXEC` 拒绝时的可读页回退、ARM64 汇编参数兼容，以及 Zig glibc 的弱引用 `getaddrinfo_a`。补丁反向校验通过。
- Box64 保持通用 Release O3 构建，593 个目标编译链接通过，引擎仓库提交 `bb90423120c3ab3c1d7bb64e9969428633ae48bf`。
- 公共引擎 Release 已上传 ZIP，包含 `box64-pie-stripped`、MIT 许可、authority、Android 补丁与 source.json。

## 交付包

- r21 APK：`TouhuVore-Ikemen-Wine-ARM64-1.0.0-r21.apk`，2,111,950,617 字节，versionCode 127、versionName 1.0.20，v2/v3 签名验证通过。
- APK SHA-256：`795681e9b2a742d8e44e6fd3c486f231c044f1e5a41f60dda4a15c06bd15ba58`。
- O3 盒内 `libbox64.so` SHA-256：`a7c63b4da597c33ea8e6849718c3d62067ff8595e8635b0a1bec01870eb99426`，与打包工作副本一致。
- r21 已安装到手机 `JXB0221819006346` 并启动到完整主菜单，渲染遥测显示 `game_submit_fps=31.850`，xserver 状态为 ACTIVE，通过截图核对菜单已正常显示。
- 包内仍沿用 r20 已真机验证过的激进 Go 配置：`BIGBLOCK=3 CALLRET=1 STRONGMEM=0 SAFEFLAGS=2 DF=1 PAUSE=0`，以及 960×540、music PCM、VirGL/Wine 9.2 设置。

## 尚有阻碍与待验证

- r21 的完整对战复测未完成。手机被另一个并行任务的 Android Desktop 自动化持续占用，全局手势层会抢走滑动和前台，甚至使 `dumpsys window` 的焦点变成 null。此环境问题不应当算作 r21 的兼容性或性能失败。
- 已制作但未完成有效对照的 r21 变体有 `CALLRET=2`、`CALLRET=3`、`FORWARD=1024`、`PAUSE=1`、`DIRTY=1`、`mesa_glthread=true`、`STRONGMEM=1`。在未获得真机帧率与稳定性前，不把这些未验证选项写入默认配置。
- 先前的 P2-only 触控布局被持久化；尝试通过快捷菜单切换时被并行任务的全局手势层截走。未清除应用数据，避免丢失游戏存档与容器。
- 运行时二进制的 Wine 仍是上游 Wine 9.2 glibc 构建，APK 不包含可现场重建的 Wine 9.2 源码树。只升级并重建了当前工程实际管理的 Box64 源码。GameNative 最新主线上游已迁移到 Proton 11/FEX/不同容器路线，直接替换会和当前直接打包 glibc 路径不兼容，需单独移植验证。
- r21 APK 未上传 PikPak，未更新平板。
