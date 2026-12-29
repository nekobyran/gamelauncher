# Must You 1.3.10 · Android 导航与工作台

[Android ARM64 安装包](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.10/MustYou-1.3.10-android-arm64-v8a.apk)和[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.10/MustYou-1.3.10-corresponding-source.zip)随本版发布。Windows x64 继续使用 [1.3.7](https://github.com/nekobyran/gamelauncher/releases/tag/mustyou-rust-ui-v1.3.7)。

- 底部导航改用手机端实际字号、行高和字距测量，消除图标与文字的纵向偏移。
- 设置和资源分类栏逐项测量标签高度。纯中文和中英文混排标签各自居中，不改变点击区域。
- 空页面说明按实际文字宽度居中，保留原有防截断空间。
- AI 工作台按原版的紧凑列表字号和字距显示工具说明，修正输入提示的行高和禁用按钮的字色。

## Android 界面对照

在同一台 Android 12 x86_64 模拟器上逐页对照 Flutter 原图与 RustUI 验收构建。全部像素按 RGBA 四通道严格比较，保留状态栏、时间和联网内容。验收分阶段采集受影响的 22 页，未改动的兼容性测试中心沿用 1.3.9 原图。此项对照不代表已经在 ARM64 手机上安装本次更新。

| 检查项 | 1.3.9 | 1.3.10 |
| --- | ---: | ---: |
| 打包编辑页相同像素 | 95.15332% | 95.57471% |
| 打包编辑页不同像素 | 9,926 | 9,063 |
| 整体相同像素 | 95.05906% | 95.54104% |
| 整体不同通道字节 | 544,776 | 455,797 |
| 配对控件边界相同 | 175 / 175 | 175 / 175 |
| 全屏逐像素一致的页面 | 0 / 23 | 0 / 23 |

21 页不同像素减少。资源搜索设置页多出 10 个不同像素，两次截图在系统状态栏以下完全相同。封面、圆角边缘和文字渲染仍有差异。详见[逐页数据](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.10/verification/mustyou-ui-20261226/alignment-v1.3.10.json)。

安装包内含 Wine 和 KRKR 空白模板，不含游戏、签名私钥或个人资料。组合应用按 AGPL-3.0-only 分发。源码附件收录本版实际使用的 RustUI 组件与 Box64 源码，各组件保留原有许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。