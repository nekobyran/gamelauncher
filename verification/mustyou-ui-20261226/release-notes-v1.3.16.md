# Must You 1.3.16 · Windows 文字、阴影与打包编辑页

下载 [Windows x64 压缩包](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.16/MustYou-1.3.16-windows-x64.zip)和[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.16/MustYou-1.3.16-corresponding-source.zip)。完整解压后运行 `gamelaucher_must_you.exe`。Android ARM64 使用 [1.3.12](https://github.com/nekobyran/gamelauncher/releases/tag/mustyou-rust-ui-v1.3.12)。

- Windows 按原版 Impeller 的文字亮度修正字形边缘，限制每段文字合成的绘制范围。弹窗使用单层投影，重复绘制时复用阴影。
- 打包编辑页修正中文游戏名基线、滑块末端留白和展开箭头位置。主页按实际文字宽度居中显示多行说明。
- 设置页按照原版 13 种引擎的图标映射补齐 9 个 Material 图标，修正图标居中、标题字重和来源选项的间距。

## Windows 界面对照

使用本版正式程序重新采集全部 23 页。与原版 Flutter 在 100% 显示缩放下对照，按 1280 × 820 客户区比较每个像素的 RGBA 四通道。原版离线采集曾在测试结束时报告辅助功能句柄未释放。重新采集通过，正式统计采用的 19 张离线基准图逐像素不变。另 4 页沿用独立的联网基准，未剔除在线内容。

| 检查项 | 1.3.15 | 1.3.16 |
| --- | ---: | ---: |
| 打包编辑页相同像素 | 96.88196% | 99.18588% |
| 打包编辑页不同像素 | 32,727 | 8,545 |
| 主页相同像素 | 99.25295% | 99.88300% |
| 设置页相同像素 | 97.88834% | 99.49247% |
| 23 页整体相同像素 | 97.50215% | 98.49556% |
| 整体不同通道字节 | 1,673,687 | 953,369 |
| 配对控件边界相同 | 87 / 91 | 87 / 91 |
| 全屏逐像素相同 | 0 / 23 页 | 0 / 23 页 |

23 页的差异像素全部减少，共减少 239,817 个。打包编辑页的 13 个配对控件边界全部相同。剩余差异集中在资源页的封面加载状态和采样、分隔线、文字边缘及控件小数坐标。[查看逐页数据](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.16/verification/mustyou-ui-20261226/windows-alignment-v1.3.16.json)。

Wine、KRKR 空白模板与五个引擎库均与 1.3.15 逐字节相同。运行时许可说明更新了图标字体生成命令。组合应用按 AGPL-3.0-only 分发，源码包含本版使用的 RustUI 和 Box64，各组件保留原许可。Material Icons 来自 Flutter 3.47.8 SDK，按 CC BY 4.0 提供。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。附件不含游戏、签名私钥或个人配置。