# Must You 1.3.9 · Android 中文显示修正

[Android ARM64 安装包](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.9/MustYou-1.3.9-android-arm64-v8a.apk)与[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.9/MustYou-1.3.9-corresponding-source.zip)随本版发布。Windows x64 继续使用 [1.3.7](https://github.com/nekobyran/gamelauncher/releases/tag/mustyou-rust-ui-v1.3.7)。

- Android 中文界面优先使用系统的 Noto Sans CJK SC 字体，修正部分汉字和全角标点的字形。
- 标题上下均分行间留白，修正设置、打包记录和工具页面标题偏高的问题。
- 按实际字体的全角字宽定位后续文字，保留每行首字位置和原来的换行规则。
- 按 [Flutter Impeller 的字形绘制方式](https://github.com/flutter/flutter/blob/master/engine/src/flutter/impeller/typographer/font_glyph_pair.h)处理灰色文字边缘。深色文字按 [Skia 亮度规则](https://github.com/google/skia/blob/main/src/core/SkColorData.h)复用原来的绘制路径，彩色字形保留自身颜色。

## 界面对照

在同一台 Android 12 x86_64 模拟器上使用中文配置，逐页对照 Flutter 原图与 RustUI 验收构建。比较 320 × 640 整张截图的红、绿、蓝和透明度四个通道，保留状态栏、时钟和在线内容。此项验收不代表已经在 ARM64 手机上安装本次更新。

| 检查项 | 1.3.7 | 1.3.9 |
| --- | ---: | ---: |
| 打包游戏编辑页相同像素 | 93.36523% | 95.15332% |
| 打包游戏编辑页差异像素 | 13,588 | 9,926 |
| 23 页相同像素 | 92.93253% | 95.05906% |
| 边界相同的配对控件 | 175 / 175 | 175 / 175 |
| 全屏逐像素相同的页面 | 0 / 23 | 0 / 23 |

全部 23 页的差异像素均减少。资源页仍受封面与联网状态影响，字形边缘和图标渲染仍有差异。[查看逐页数据](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.9/verification/mustyou-ui-20261226/alignment-v1.3.9.json)。

APK 内含 Wine 和 KRKR 空白打包模板，不含游戏、签名私钥或个人资料。组合应用按 AGPL-3.0-only 分发。源码附件含实际使用的 RustUI 组件和 Box64 源码，独立组件保留原许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。