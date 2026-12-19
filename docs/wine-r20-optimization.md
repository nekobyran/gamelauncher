# Touhu Vore Wine 运行时对比与 r20 优化记录

日期：2026-12-19。测试手机为 `JXB0221819006346`（Android 12、ARM64、2676×1236），未更新平板。

## 新旧包的关系

- 旧包 `app.gamelauncher.touhu.vore` 1.0.31（113）是 MUGEN 1.1 游戏内容，使用 Box64 + Wine 9.2 glibc 运行时。
- 新 Wine 包 `app.gamelauncher.touhu.wine` 是 Ikemen GO 1.0.0-r2 内容，也使用 Box64 + Wine 9.2 glibc 运行时。
- 两者的游戏引擎、资源组织、渲染路径和启动流程都不同，不能把全部帧率差异归因于 Wine 或 Box64。旧版此前同机记录为冷启约 9.9 秒到 MUGEN 进程、主菜单提交约 36.5 FPS；这两项目前没有在同一轮重新采集，仅作侧证。
- 已核对两包均有 ARM64 Box64、Wine 9.2、VirGL 和 glibc 启动器，APK 对齐通过不代表运行时 JIT 指令地址或原子操作自然对齐。

## 同流程真机采样

指标为 launcher 的 `stage=renderer_telemetry` 中 `game_submit_fps`（窗口内容提交率）与 `fresh_output_p95_ms`，不是独立物理屏幕 present 数。流程为冷启动，经过主菜单、默认 P1/P2 角色、默认场景、对战并输入 J/K 与方向操作。采样前后截图核对场景与角色；被其他应用抢到前台的轮次不计为对战结果。

| 版本 | 改动 | 关键观察 |
|---|---|---|
| r18c（113→124 之后） | 原稳定预设，O2 Box64 | 启动 `am start -W` 838 ms（仅启动 Activity）；55 秒时菜单/过渡仍约 6.7 FPS；`battle5` 9.1 FPS；同场景稳定 `battle30` 29.706 FPS，p95 41.20 ms |
| r19（125） | 只把 `BOX64_DYNAREC_DF` 从 0 改为 1 | 主菜单峰值约 26.5–27.7 FPS；同场景稳定 30.201–30.726 FPS，p95 38.39–41.14 ms；相对 r18c 差异接近噪声，不能把 30.7 当成 DF 的确定收益 |
| r20 实验变体（同 O3 Box64 与环境） | `BIGBLOCK=3 STRONGMEM=0 CALLRET=1`，保持 `SAFEFLAGS=2` | `battle5` 49.006 FPS，p95 28.98 ms；输入操作后的 `battle35` 43.035 FPS，p95 28.50 ms；约 43% 的稳定帧率提升。该局持续到自然结束，闲置约一小时后仍能回到角色选择，未观察到进程退出 |
| r20 正式包（126） | O3 Release Box64 + 上述环境，`Build-IkemenWine.ps1` 改为直接打引擎构建产物 | 已安装启动到主菜单；首轮记录到完成前前台被其他应用抢占，尚未计为正式包的对战成绩。包内 `libbox64.so` 已核对来自 O3 工作副本 |

实验轮的对战数值来自当时已核对截图的采样记录，后续同名重测清空了该临时目录，归档时未保留原始日志，公开 CSV 暂不收录该轮。正式 r20 的独立复测仍需重新采集。控制实验 `SAFEFLAGS=1` 出现只显示触控层、游戏黑屏，不能交付，继续固定 `SAFEFLAGS=2`。`o3base`、`o3bb3sm1`、`o3bb3sm0cr2` 变体已制作但未完成有效测试，因此不把 r20 的 43% 提升进一步拆归给单个参数。

## Box64 上游与对齐研究

本项目固定的 Box64 为 `21cf1b4f`（11 月 27 日）。本次升级到上游 `c1e220fd`（12 月 18 日），区间有 221 个提交、287 个文件变化，MIT 许可。实际复用内容包括 ARM64 REP MOVS/STOS/LODS/CMPS/SCAS 向量化、LOCK CMPXCHG8B 单 CAS、立即数 IMUL、标量/打包移位和旋转、浮点/整数转换、打包整数和向量运算重写，以及信号/寄存器恢复修复。上游 592 个构建目标全部通过本项目构建队列，版本仍为 0.4.5 `nogit`。

保留 Android glibc 三项补丁：mprotect 内核直调、SELinux 拒绝 `PROT_EXEC` 时保留可读页并继续跟踪客户机保护、ARM64 汇编参数兼容。另为 Zig 自带的 glibc 目标补上弱引用 `getaddrinfo_a`，因为该目标头文件声明了符号却不提供独立 `libanl` 链接桩；主机 libc 导出时仍正常使用，未导出时返回 `EAI_SYSTEM`。

对齐相关参考：

- `BOX64_DYNAREC_ALIGNED_ATOMICS=0` 默认会为动态地址原子操作生成对齐检查及回退；设为 1 只在确定对齐时删除回退，但未对齐 LOCK 会 `SIGBUS`。本包保持默认 0，没有用牺牲未对齐兼容来换速度。
- Box64 上游 `[ENV] Introduce BOX64_DYNAREC_ALIGNMENT` 在 Box64EC 中默认重建触碰未对齐 LRCPC 访问的 Dynablock，设为 0 可保留已打补丁的块以加速但会失去部分内存顺序保证。Linux 版文档明确尚未提供这个环境变量；Linux 的 `src/libtools/sigtools.c` 收到未对齐访问异常时已会标记块重新生成，所以不照搬 Box64EC 的开关。
- 设备 `/proc/cpuinfo` 特性包含 `atomics`、`lrcpc`，但不含 `lrcpc2`/`lrcpc3`；Box64 ARM64 pass0 的 LRCPC 快路径要求 `lrcpc && lrcpc2 && uscat`，该路径在当前手机不启用，不能把这项当作已经提速的原因。
- 上游未关闭问题 [#4769](https://github.com/ptitSeb/box64/issues/4769) 指出 ARM64 Dynarec 的 LOCK 读改写跨 64 字节缓存行仍可能异常，[#4797](https://github.com/ptitSeb/box64/issues/4797) 记录 16 位 LOCK XCHG。这两项仅作风险参考，未宣称是当前故障根因；没有擅自强制 LSE 原子快路径。
- [FEX-Emu 内存模型文档](https://github.com/FEX-Emu/FEX/blob/main/FEXCore/docs/MemoryModelEmulation.md) 和 `FEXCore/Source/Interface/Config/Config.json.in` 提供另一套 ARM64 上模拟 x86 TSO 的设计参考：TSO 需要原子访存/屏障，非对齐访问回退变慢。Box64 的 `STRONGMEM=0` 正好关掉这类额外屏障，是这次激进提速的重要候选来源，也带来弱内存序竞态风险。该风险不是靠一次加载测试可以排除。
- 上游比较：[21cf1b4f…c1e220fd](https://github.com/ptitSeb/box64/compare/21cf1b4f98c5f0975b191bb2dea8e0961db2d46f...c1e220fd638b630c13f9090e04fbf54bd8b76ac4)。

## 本次打包与工程改动

- Box64 构建从 `RelWithDebInfo`（`-O2 -g`）改为 `Release`（通用 `-O3`），源升级与 Android 补丁继续由 `box64_authority.py` 校验。
- `Build-IkemenWine.ps1` 不再从旧 BaseApk 提取 `libbox64.so`，改为从 Box64 引擎构建目录读取 `box64-pie-stripped`，再写入应用 ID 与解释器槽位。否则仅更新引擎仓库不会进入 APK。
- Go 通用默认环境改为 `BIGBLOCK=3 CALLRET=1 STRONGMEM=0`，继续固定 `SAFEFLAGS=2`、`DF=1`、`PULSE_LATENCY_MSEC=144`、`NATIVEFLAGS=0`。改动在 `Resolve-Box64GameEnvironment.ps1` 与 `windows_box64_defaults.dart` 同步，没有按游戏名或路径加特判。
- 正式包：`D:\vibecoding\release\gamelaucher\android\wine-apk\TouhuVore-Ikemen-Wine-ARM64-1.0.0-r20\TouhuVore-Ikemen-Wine-ARM64-1.0.0-r20.apk`，版本码 126、versionName 1.0.19，2,111,938,329 字节，v2/v3 签名验证通过。APK 内嵌环境变量已核对，`libbox64.so` 与 O3 工作副本一致。
- 打包临时目录放在 D 盘 NVMe，避开 H 盘随机对齐的长时间阻塞；这只影响交付速度，不影响 APK 内容。
- E 盘分区报告 `Full Repair Needed`，本轮未格式化和修复，也未再往 E 盘写产物。

核验摘要：r20 APK SHA-256 `c6d94c7cde0a5c1e7a5a0a209bdb31a755affc9f8d1a6f5d8356f61a173071fc`；Box64 0.4.5 O3 引擎产物 SHA-256 `92182c9e8243eb524d57618aeb2aa251c3aa4e6ff14d0b220f8dc26b7551d77c`；写入应用解释器槽位后的 APK 内 `libbox64.so` SHA-256 `8aebf38699ee4d93a9ea7354b21dde023a1911d286ead91ba2176dfb18c5febf`。

## 未关闭事项

- 正式 r20 包的对战复测被手机上前台切换打断，需在手机空闲时重测冷启、进入对战、出招与持续稳定性，再决定是否把激进预设扩展为全部 Go 程序的默认。
- `STRONGMEM=0` 去除的普通访存屏障、`CALLRET=1` 的返回代码处理仍需多场景验证；若出现随机卡死或异常，优先回退 `STRONGMEM` 与 `CALLRET`，保留 O3 Box64、BIGBLOCK 和上游修复。
- 未上传新 APK 到 PikPak，未更新 GitHub Release 附件和发布页，也未更新平板。旧 r18/r19 或大型上传的云端状态未在这一轮重新确认。
