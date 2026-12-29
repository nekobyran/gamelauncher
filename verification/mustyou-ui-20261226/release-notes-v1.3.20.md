# Must You 1.3.20 · Windows 资源封面与圆角裁切

下载 [Windows x64 压缩包](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.20/MustYou-1.3.20-windows-x64.zip)和[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.20/MustYou-1.3.20-corresponding-source.zip)。完整解压后运行 `gamelaucher_must_you.exe`。Android ARM64 使用 [1.3.12](https://github.com/nekobyran/gamelauncher/releases/tag/mustyou-rust-ui-v1.3.12)。

- 按原版 Flutter 的处理顺序先缩放 JPEG 到缓存宽度，再按卡片的实际尺寸居中裁切。Windows 渲染使用四个相邻像素的定点采样权重。
- 让图片与卡片共用外层圆角，修正小数列宽和滚动区域边界重复裁切造成的色差。
- 仅在启用所需字体依赖时编译中文省略号的字体选择逻辑。正式构建使用 `flutter-skia`。

## Windows 界面对照

在相同环境中运行原版 Flutter 程序和本版正式程序，按 100% 显示缩放比较 1280 × 820 客户区的全部 RGBA 通道。固定基准中原版显示 7 张封面，迁移版显示 15 张。另一组使用原版“重新读取资源库”按钮刷新一次后的画面，两版均显示 15 张封面。两组比较均不裁掉联网内容。

| 检查项 | 1.3.19 | 1.3.20 |
| --- | ---: | ---: |
| 固定基准下资源页相同像素 | 75.19341% | 78.54106% |
| 固定基准下 23 页整体相同像素 | 98.88716% | 99.03271% |
| 封面齐全时资源页相同像素 | 92.21808% | 99.12910% |
| 封面齐全时资源页不同像素 | 81,679 | 9,141 |
| 封面齐全时 23 页整体相同像素 | 99.62737% | 99.92784% |
| 打包编辑页相同像素 | 99.96456% | 99.96456% |
| 原始控件边界相同 | 87 / 91 | 87 / 91 |

封面齐全时，23 页共 24,140,800 个像素，仍有 17,419 个像素不同。资源页比上一版减少 72,538 个差异像素，其他 22 页差异数不变。主页逐像素相同。打包编辑页 13 个控件边界均相同，仍有 372 个像素相差一个色阶。翻译、引擎状态和 AI 配置有 4 个控件边界存在小数差异，最大为 0.915 像素。[查看逐页数据](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.20/verification/mustyou-ui-20261226/windows-alignment-v1.3.20.json)。

除主程序外，压缩包其余 14 个文件与 1.3.19 逐字节相同，包含 Wine 和 KRKR 空白模板以及五个引擎库。组合应用按 AGPL-3.0-only 分发，源码包含本版实际使用的 RustUI 和 Box64，各组件保留原许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。附件不含游戏、签名私钥或个人配置。