# Must You 1.3.8 · Android 单行输入框修正

本次只更新 Android ARM64 启动器和对应源码。Windows x64 继续使用 [1.3.7](https://github.com/nekobyran/gamelauncher/releases/tag/mustyou-rust-ui-v1.3.7)。

RustUI 的单行填充式输入框按主字体统一文字基线，使用回退字体时，已输入的文字和输入法组合文本不再跟随不同字体的基线跳动。实现参考 [Flutter EditableText 的默认行高规则](https://api.flutter.dev/flutter/widgets/EditableText/strutStyle.html)。没有按游戏名称指定偏移。

## 打包页验收

使用 Android 12 原生 x86_64 验收构建，与同一台 320 × 640 模拟器上的 Flutter 原图逐像素比较。这项对照不代表已在 ARM64 手机上重新安装 1.3.8。

| 检查项 | 1.3.7 | 本次修正 |
| --- | ---: | ---: |
| 游戏名称文字纵向范围，原版为 263 至 278 | 265 至 280 | 263 至 278 |
| 游戏名称输入框内不同像素 | 856 | 592 |
| 系统状态栏不同像素 | 195 | 490 |
| 状态栏以下不同像素 | 13,393 | 13,129 |
| 整屏完全相同的像素比例 | 93.36523% | 93.35010% |
| 配对控件边界相同 | 7 / 7 | 7 / 7 |

两次迁移版截图中，状态栏以下的变化仅限于游戏名称文字。整屏统计保留了时钟和状态图标差异。文字抗锯齿等差异仍然存在，尚未达到逐像素一致。

APK 包含 Wine 和 KRKR 空白模板，不含游戏、签名私钥或个人配置。启动器按 AGPL-3.0-only 分发。源码附件包含本次使用的 RustUI 组件与 Box64 源码，独立组件保留原许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。