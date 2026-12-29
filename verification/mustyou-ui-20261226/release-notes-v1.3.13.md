# Must You 1.3.13 · Windows x64

下载 [Windows x64 压缩包](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.13/MustYou-1.3.13-windows-x64.zip)或[同版源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.13/MustYou-1.3.13-corresponding-source.zip)。完整解压后运行 `gamelaucher_must_you.exe`，保留同目录下的打包模板和许可文件。Android ARM64 使用 [1.3.12](https://github.com/nekobyran/gamelauncher/releases/tag/mustyou-rust-ui-v1.3.12)。

- 设置页的开关副标题使用原版正文颜色，调整滑块数值的排版。多方案插帧页相同像素从 98.69970% 提升到 99.03096%。
- 桌面资源页沿用缩略图，按可见范围和相邻行加载封面。打包编辑页在两行像素之间居中绘制分隔线，保留原主题的透明度。
- Wine 和 KRKR 两套空白模板及五个引擎库与 Android 1.3.12 逐字节相同。

## Windows 界面对照

在 100% 显示缩放下，按 1280 × 820 客户区逐像素比较 RGBA 四个通道。先采集 Windows 1.3.12 候选版 23 页，再用 1.3.13 正式程序补拍受影响的 13 页。逐页数据中的 alignment 表示补拍，type 表示沿用候选版。统计保留在线资源的加载差异。

| 检查项 | 1.3.7 | 1.3.13 |
| --- | ---: | ---: |
| 整体相同像素 | 97.03553% | 97.06561% |
| 资源页相同像素 | 67.27229% | 67.40939% |
| 打包编辑页相同像素 | 96.79983% | 96.79983% |
| 打包编辑页边界相同 | 13 / 13 | 13 / 13 |
| 全部配对控件边界相同 | 87 / 91 | 87 / 91 |
| 全屏逐像素相同 | 0 / 23 页 | 0 / 23 页 |

打包编辑页分隔线仍有色差。该页平均每通道绝对差从 0.18967 变为 0.19188。资源页的封面加载状态和采样、部分文字和控件的小数坐标仍有差异。[查看逐页数据](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.13/verification/mustyou-ui-20261226/windows-alignment-v1.3.13.json)。

组合应用按 AGPL-3.0-only 分发。对应源码含本版使用的 RustUI 和 Box64，各组件保留原许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。附件不含游戏、签名私钥或个人配置。