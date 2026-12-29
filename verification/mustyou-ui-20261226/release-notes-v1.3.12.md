# Must You 1.3.12 · Android 设置与资源封面

[Android ARM64 安装包](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.12/MustYou-1.3.12-android-arm64-v8a.apk)和[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.12/MustYou-1.3.12-corresponding-source.zip)随本版发布。Windows x64 继续使用 [1.3.7](https://github.com/nekobyran/gamelauncher/releases/tag/mustyou-rust-ui-v1.3.7)。

- 修正设置项副标题的基线、禁用态颜色、调色板选中效果和滑块数值的宽度。引擎状态页使用与原版一致的刷新图标。
- Android 优先使用系统 Roboto，按实际可用字重处理加粗，调整混排文字的垂直位置。
- 资源页按原版从原图生成封面，只为可见卡片和上下邻近行加载图片。实测滚出首屏后四张新封面正常显示，返回首屏后两张原封面正常显示。

## Android 界面对照

在 Android 12 x86_64 模拟器上与原版 Flutter 对照。23 页均按 320 × 640 原始全屏比较 RGBA 四个通道，保留时间、状态栏和在线内容。资源页在封面修正后重新采集，其余 22 页沿用本版修正封面前的截图。本次没有在 ARM64 手机上重新安装。

| 检查项 | 1.3.11 | 1.3.12 |
| --- | ---: | ---: |
| 打包编辑页相同像素 | 98.66602% | 98.81250% |
| 资源页相同像素 | 81.18994% | 99.26221% |
| 整体相同像素 | 97.68406% | 99.11126% |
| 整体不同通道字节 | 302,555 | 113,664 |
| 原有控件边界相同 | 175 / 175 | 175 / 175 |
| 新增核对的滑块边界相同 | 3 / 5 | 5 / 5 |
| 全屏逐像素相同 | 0 / 23 页 | 0 / 23 页 |

21 页差异减少。资源设置和下载管理受状态栏时间变化影响，整屏差异分别增加 89 和 110 个像素。两页在状态栏以下的差异分别减少 21 个像素和保持不变。部分文字、圆角和边框仍有差异。[查看逐页数据](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.12/verification/mustyou-ui-20261226/alignment-v1.3.12.json)。

安装包内含 Wine 和 KRKR 空白模板，不含游戏、签名私钥或个人配置。组合应用按 AGPL-3.0-only 分发。源码附件收录本版实际依赖的 RustUI 组件与 Box64 源码，各组件保留原许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。