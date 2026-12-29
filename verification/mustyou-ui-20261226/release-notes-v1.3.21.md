# Must You 1.3.21 · Android 打包弹窗与按钮

下载 [Android ARM64 安装包](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.21/MustYou-1.3.21-android-arm64-v8a.apk)和[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.21/MustYou-1.3.21-corresponding-source.zip)。Windows x64 使用 [1.3.20](https://github.com/nekobyran/gamelauncher/releases/tag/mustyou-rust-ui-v1.3.20)。

- 共享弹窗组件采用原版 FlutterDesign 主题的 20 dp 移动端圆角。打包页的弹窗外观与点击区域使用相同半径。
- 按设备像素对齐移动端按钮的垂直位置，保留水平布局的小数宽度。修正 AI 工作台快捷操作的禁用态轮廓。
- ARM64 正式安装包通过 APK v2、v3 签名和 16 KB 对齐检查。Wine 与 KRKR 两个空白模板、五个引擎库均与 1.3.12 逐字节相同。

## Android 界面对照

在 Android 12 x86_64 隔离模拟器上以相同界面代码的测试构建采集 23 页，与原版 Flutter 的 320 × 640 原始截图比较全部 RGBA 通道。整屏统计包括系统时间、状态栏和联网内容。本次未在 ARM64 手机上重新安装。

| 检查项 | 1.3.12 | 1.3.21 |
| --- | ---: | ---: |
| 打包编辑页相同像素 | 98.81250% | 98.92627% |
| 打包编辑页不同像素 | 2,432 | 2,199 |
| 主页不同像素 | 2,219 | 1,798 |
| 23 页整体相同像素 | 99.11126% | 99.12589% |
| 整体不同通道字节 | 113,664 | 112,258 |
| 配对控件边界相同 | 180 / 180 | 180 / 180 |

打包编辑页的 7 个配对控件边界全部相同。23 页均未达到整屏逐像素相同，其中 13 页的整屏差异数受状态栏变化影响而增加。另查状态栏下方区域，9 页合计减少 1,711 个差异像素，其余 14 页不变。[查看逐页数据](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.21/verification/mustyou-ui-20261226/alignment-v1.3.21.json)。

组合应用按 AGPL-3.0-only 分发，源码包含本版实际使用的 RustUI 和 Box64，各组件保留原许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。附件不含游戏、签名私钥或个人配置。