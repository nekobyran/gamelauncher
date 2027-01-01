# Must You 1.3.28 · 首次设置与运行组件

[Windows x64](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.28/MustYou-1.3.28-windows-x64.zip) · [Android ARM64](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.28/MustYou-1.3.28-android-arm64-v8a.apk) · [对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.28/MustYou-1.3.28-corresponding-source.zip)

Windows 版请完整解压，保留程序旁的 `packaging-shell` 目录，再运行 `gamelaucher_must_you.exe`。Android 版适用于 ARM64 设备。

## 第一次打开

引导页默认勾选适合当前平台和处理器的可下载引擎。选择「暂不下载」后，可从「设置」里的「运行组件」重新选择。直接按系统返回键退出引导，下次启动仍会询问。确认下载后可以回到主页，应用运行期间会依次处理所选任务。

## 界面和操作

- 修正 Android 底栏和打包弹窗下方被裁切的问题。Material You 从系统读取浅色和深色所需的色板。
- Windows 使用共享的自绘标题栏。窗口按钮和鼠标命中区域由 Must You 管理。
- 虚拟按键支持触摸拖动和 12 个内置图标。修复宏的无限循环开关和兼容性测试的音频确认开关。
- 打包记录为空时提供简短的读屏说明，有多个任务时逐条通知进度。Windows 用鼠标操作导航时不再显示键盘焦点框。
- 本版直接引用共享 Must You 框架。解压对应源码时请保留三个同级目录，构建说明见压缩包内的 README。

## 对照范围

标准设置页面 1 的分类和详情单独记录。Flutter 的旧版设置标签页不参与新版设置的像素统计。资源页受联网内容影响，原版引擎状态弹窗下方仍是旧设置页。虚拟按键图标使用可滚动弹窗，原版使用底部面板。尚未达到全应用逐字节一致。

Windows x64 在 1280 × 820 客户区采集，Android ARM64 在 MuMu 11 的 320 × 640、160 dpi 环境采集。两端均已走通首次设置的清空、全选和暂不下载。Windows 录得导航和设置详情的渐隐中间帧。未用本轮测试触发真实组件下载或授予文件权限。

Windows 首次设置完整窗口与原版相同的像素占 98.82555%，三个标题栏按钮的位置和尺寸一致。接入标题栏前的 11 个内容区里，有 2 个逐字节一致，46/49 个已配对控件的边界相同。这组数字不代表最终版本的整窗对照。

Android 在同一设备、同一访客环境下对照。首次设置相同像素占 89.21191%。其余 11 页保留系统状态栏和联网内容，相同像素占 94.92414%，0 页整屏一致，67/68 个已配对控件的边界相同。主导航和打包记录均采到过渡画面，未证明逐帧一致。原版与迁移版均出现 DLsite 加载失败，其他来源仍能显示条目。
