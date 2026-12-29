# Must You 1.3.14 · Windows x64

下载 [Windows x64 压缩包](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.14/MustYou-1.3.14-windows-x64.zip)或[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.14/MustYou-1.3.14-corresponding-source.zip)。完整解压后运行 `gamelaucher_must_you.exe`。Android ARM64 使用 [1.3.12](https://github.com/nekobyran/gamelauncher/releases/tag/mustyou-rust-ui-v1.3.12)。

- 打包编辑页的高级参数副标题采用原版展开组件的正文颜色。设置摘要、渲染证据和文本缩放说明也改用正文颜色。
- 桌面设置入口按紧凑布局缩小图标与文字间的距离，文字左移 4 像素，入口外框与点击区域不变。
- 辅助功能激活仅在键盘操作时显示焦点提示的按钮后，不再额外保留键盘焦点框。独立的焦点请求和键盘导航仍走原有处理。

## Windows 界面对照

在 100% 显示缩放下，将 Windows 程序的 1280 × 820 客户区与原版 Flutter 逐像素对照，严格比较 RGBA 四通道。使用正式程序采集 22 页。未改动的主页沿用上版报告中的原始截图。完整统计包括在线内容，资源页原版截图有 7 张封面，本版显示 15 张。

| 检查项 | 1.3.13 | 1.3.14 |
| --- | ---: | ---: |
| 打包编辑页相同像素 | 96.79983% | 96.88196% |
| 工程页相同像素 | 98.44160% | 98.93721% |
| 设置页相同像素 | 97.03897% | 97.88834% |
| 资源页相同像素 | 67.40939% | 67.90339% |
| 整体相同像素 | 97.06561% | 97.24518% |
| 整体不同通道字节 | 1,961,524 | 1,830,323 |
| 配对控件边界相同 | 87 / 91 | 87 / 91 |
| 全屏逐像素相同 | 0 / 23 页 | 0 / 23 页 |

16 页差异减少，7 页持平，共减少 43,350 个差异像素。打包编辑页 13 个配对控件的边界全部一致。其余页面仍有 4 个控件存在小数坐标差，最大为 0.915 像素。封面加载状态、文字边缘、阴影和分隔线仍有差异。[查看逐页数据](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.14/verification/mustyou-ui-20261226/windows-alignment-v1.3.14.json)。

压缩包内除主程序外，其余 14 个文件与 1.3.13 逐字节相同，包括 Wine 和 KRKR 空白模板及五个引擎库。组合应用按 AGPL-3.0-only 分发，源码包含本版使用的 RustUI 和 Box64，各组件保留原许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。附件不含游戏、签名私钥或个人配置。