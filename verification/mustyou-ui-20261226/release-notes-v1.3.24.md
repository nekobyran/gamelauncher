# Must You 1.3.24 · 导航与独立页面转场

下载 [Windows x64](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.24/MustYou-1.3.24-windows-x64.zip)、[Android ARM64](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.24/MustYou-1.3.24-android-arm64-v8a.apk) 或[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.24/MustYou-1.3.24-corresponding-source.zip)。Windows 请完整解压后运行 `gamelaucher_must_you.exe`。

## 页面切换

- 主页、工程、资源和设置通过 `AppAdaptiveNavigationView` 的四页接口使用 `AppNavigationPageStack`。按原版 FlutterDesign，页面在 180 毫秒内渐隐和渐显，侧栏模式沿竖向移动，底栏模式沿横向移动，最大位移为 12 个逻辑像素。
- 打包记录、完整设置等独立页面通过 `AppIndependentPageRouteStack` 进入和返回。进入时长为 260 毫秒，返回为 300 毫秒。减少动画开启时直接切换。对话框继续使用独立的弹窗动画。
- Windows 资源卡圆角改用 Flutter Impeller 对等半径圆角矩形的等角分段算法。封面齐全时资源页最大单通道偏差从 110 降至 19。

## 验证

在 Windows 正式程序与 Android API 31 原生 x86_64 测试程序上开启动画，连续采集主页切换工程、打开打包记录及返回的画面，三次均观察到中间帧。Windows 快速切回工程、打包记录返回工程后，内容区分别与目标稳态逐像素相同。未逐帧证明与 Flutter 原版的动画完全相同。

静态对照关闭动画，保留全画面。下表的第二组仅替换资源页，其他页面使用相同证据。

| 环境 | 23 页相同像素 | 严格相同控件边界 |
| --- | ---: | ---: |
| Windows 固定基准，原版 7 张封面，本版 15 张 | 99.05046% | 87 / 91 |
| Windows 两版均加载 15 张封面 | 99.94685% | 87 / 91 |
| Android 首次加载出现 NextMoe 重试栏 | 98.73792% | 178 / 180 |
| Android 正常显示资源列表 | 98.98395% | 180 / 180 |

Windows 打包编辑页 13 个控件边界均一致，仍有 7 个像素相差一个色阶。主页、PC 引擎和资源设置整页相同。Android 保留系统状态栏，打包编辑页 7 个控件边界均相同。Android 动态验证使用与 ARM64 同源的测试构建，未在实体手机上复测本版。

查看 [Windows 逐页结果](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.24/verification/mustyou-ui-20261226/windows-alignment-v1.3.24.json)和 [Android 逐页结果](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.24/verification/mustyou-ui-20261226/alignment-v1.3.24.json)。

Wine 与 KRKR 空白模板及五个引擎库保持不变。组合应用按 AGPL-3.0-only 分发，源码包括本版使用的 RustUI 和 Box64，各组件保留原许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。附件不含游戏、私钥或个人配置。