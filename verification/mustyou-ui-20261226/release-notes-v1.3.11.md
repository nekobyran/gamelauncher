# Must You 1.3.11 · Android 打包与资源页面修正

[Android ARM64 安装包](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.11/MustYou-1.3.11-android-arm64-v8a.apk)和[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.11/MustYou-1.3.11-corresponding-source.zip)随本版发布。Windows x64 继续使用 [1.3.7](https://github.com/nekobyran/gamelauncher/releases/tag/mustyou-rust-ui-v1.3.7)。

- 打包编辑页按字体实际宽度为自定义图标按钮留出空间，选择文件时显示进度。分隔线采用原主题的透明度，并按屏幕密度对齐。
- Android 合成文字和半透明填充时，先混合前景与背景，再将结果取整。减少文字边缘和禁用按钮的色差。
- 工程页按 Material 3 的标题和正文样式排版，滚动时保留顶部与底部留白。已验证可以滚到游戏库末行。
- 资源页修正 JPEG 封面的缓存高度、搜索提示和图标按钮的间距。下载管理页复用同一按钮组件。

## Android 界面对照

使用同一份 Android 12 x86_64 验收构建采集 23 页，与同一模拟器的 Flutter 原图逐像素比较。每页 320 × 640，严格比较红、绿、蓝和透明度四个通道，保留状态栏、时间和在线内容。此项验收不能证明 ARM64 手机上已经安装本次更新。

| 检查项 | 1.3.10 | 1.3.11 |
| --- | ---: | ---: |
| 打包编辑页相同像素 | 95.57471% | 98.66602% |
| 打包编辑页不同像素 | 9,063 | 2,732 |
| 整体相同像素 | 95.54104% | 97.68406% |
| 整体不同通道字节 | 455,797 | 302,555 |
| 配对控件边界相同 | 175 / 175 | 175 / 175 |
| 全屏逐像素相同 | 0 / 23 页 | 0 / 23 页 |

23 页的差异像素均减少。资源页的整屏一致率为 81.18994%，主要差异在封面采样。圆角、边框和部分文字位置也仍有差异。[查看逐页数据](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.11/verification/mustyou-ui-20261226/alignment-v1.3.11.json)。

安装包内含 Wine 和 KRKR 空白模板，不包含游戏、签名私钥或个人资料。组合应用按 AGPL-3.0-only 分发。源码附件收录本版实际依赖的 RustUI 组件与 Box64 源码，各组件保留原许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。