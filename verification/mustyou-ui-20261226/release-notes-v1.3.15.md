# Must You 1.3.15 · Windows 资源封面

下载 [Windows x64 压缩包](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.15/MustYou-1.3.15-windows-x64.zip)和[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.15/MustYou-1.3.15-corresponding-source.zip)。请完整解压后运行 `gamelaucher_must_you.exe`。Android ARM64 使用 [1.3.12](https://github.com/nekobyran/gamelauncher/releases/tag/mustyou-rust-ui-v1.3.12)。

资源页缓存 JPEG 时保留原始宽高比，绘制时再按卡片的实际大小居中裁切。例如宽 180.8 像素的卡片仍按 181 像素解码，但不再按取整后的宽度提前裁切。缓存按图片和解码宽度复用，卡片高度改变时无须重新下载。

## Windows 界面对照

采用同一组原版 Flutter 截图，按 1280 × 820 客户区逐像素比较 RGBA 四通道。使用正式程序重新采集资源页，其余 22 页沿用 1.3.14 报告。保留联网内容，未遮盖、替换或剔除未加载的封面。

| 检查项 | 1.3.14 | 1.3.15 |
| --- | ---: | ---: |
| 资源页相同像素 | 67.90339% | 73.81364% |
| 资源页不同像素 | 336,886 | 274,852 |
| 23 页整体相同像素 | 97.24518% | 97.50215% |
| 整体不同通道字节 | 1,830,323 | 1,673,687 |
| 配对控件边界相同 | 87 / 91 | 87 / 91 |
| 全屏逐像素相同 | 0 / 23 页 | 0 / 23 页 |

原版截图有 7 张可见封面，本版显示 15 张。另一次原版联网采集中，相同的 15 个条目显示了 9 张封面，这次采集只用于确认网络加载差异，没有替换基准。其他差异包括文字边缘、阴影、分隔线和小数坐标。[查看逐页数据](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.15/verification/mustyou-ui-20261226/windows-alignment-v1.3.15.json)。

除主程序外，压缩包其余 14 个文件与 1.3.14 逐字节相同，包括 Wine、KRKR 空白模板与五个引擎库。组合应用按 AGPL-3.0-only 分发，源码包含本版使用的 RustUI 和 Box64，各组件保留原许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。附件不含游戏、签名私钥或个人配置。