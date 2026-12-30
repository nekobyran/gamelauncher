# Must You 1.3.26 · 导航、打包和浏览器

下载 [Windows x64](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.26/MustYou-1.3.26-windows-x64.zip)、[Android ARM64](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.26/MustYou-1.3.26-android-arm64-v8a.apk) 或[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.26/MustYou-1.3.26-corresponding-source.zip)。Windows 用户请完整解压，保留同目录的 `packaging-shell`，再打开 `gamelaucher_must_you.exe`。

## 页面切换

在「设置 → 完整设置 → 外观」中，可以分别选择「页面切换动画」和「顶层页面动画」。两项均支持渐隐、侧滑和缩放。开启「减少动画」后，页面直接切换。

- 主页、工程、资源和设置使用 RustUI 的 `AppAdaptiveNavigationView` 和 `AppNavigationPageStack`。默认的侧滑持续 180 毫秒，旧页淡出，新页淡入。纯渐隐和缩放采用 RustUI 标准阻尼曲线。
- 打包记录、完整设置等顶层页面通过 `AppIndependentPageRouteStack` 切换。按原版 `GameLaucherPageRoute` 的配置，默认渐隐，打开和返回各 280 毫秒。
- 文件选择器、浏览器侧栏、匹配作品预览、虚拟按键方案和打包图标使用 `AppLocalPageSwitcher`。选择器保留 12 个逻辑像素的位移，主从预览只改变透明度。对话框在移动端和桌面端分别用 400 和 520 毫秒进入，退出均为 150 毫秒。

## 打包与浏览器

- 先选择文件或目录，再手动选引擎。重新选择来源时清空引擎选择。取消、来源失效或解压失败都不会替换原有任务。ZIP 原始路径与解压后的打包目录分别保存。
- 浏览器「更多」菜单可以打开历史记录、收藏夹、下载和缓存与登录面板。历史与收藏列表按可见范围创建行。工具栏取消收藏只处理网址完全一致的记录，列表按所选记录的标识删除，避免误删相似网址。
- 网页缓存、Cookie、引擎历史和启动器共享记录分别处理。平台不支持的操作禁用。收藏删除使用隔离数据验证，未对个人浏览数据执行清理。

## 画面对照

Windows x64 正式程序和 Android API 31 原生 x86_64 测试包各对照 Flutter 原版 23 页。静态测量关闭动画，比较整个客户区或屏幕。像素的四个通道全部相同才计为相同。控件按位置和尺寸严格比较。

| 环境 | 相同像素 | 控件边界完全一致 |
| --- | ---: | ---: |
| Windows 固定基准，原版 7 张封面，本版 15 张 | 99.05337% | 87 / 91 |
| Windows 原版刷新后，两版均有 15 张封面 | 99.94976% | 87 / 91 |
| Android 保留状态栏和在线内容 | 99.17016% | 180 / 180 |

Windows 两组结果只替换了资源页的原版截图。打包编辑页 13 个控件边界均相同，仍有 7 个像素相差一个色阶。另对照 720 × 598 的两步选择器区域，文件浏览页有 10 个像素相差一个色阶，手动选择引擎页逐像素相同。Android 打包编辑页 7 个控件边界均相同。控件边界相同不代表页面字节完全相同。

单独开启动画后，Windows 将主导航与顶层页面设成不同样式。两组的三种样式都采集到中间帧，三次返回后的内容区均与打开前逐像素相同。Android 主导航设为渐隐时，「可打包游戏」标题的可见左右边界保持在第 81 和第 198 列，打包记录仍按独立设置缩放。未逐帧证明与原版完全相同。ARM64 正式包通过 v2、v3 签名和 16 KB ZIP 对齐检查，本版未在实体手机上复测。

查看 [Windows 逐页结果](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.26/verification/mustyou-ui-20261226/windows-alignment-v1.3.26.json)、[Android 逐页结果](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.26/verification/mustyou-ui-20261226/alignment-v1.3.26.json)和[动画采样与选择器测量](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.26/verification/mustyou-ui-20261226/motion-v1.3.26.json)。

Wine、KRKR 打包模板及 5 个引擎库保持不变。组合应用按 AGPL-3.0-only 分发。源码附件包含本版使用的 RustUI 和 Box64，各组件保留原许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。附件不含游戏、私钥或个人配置。