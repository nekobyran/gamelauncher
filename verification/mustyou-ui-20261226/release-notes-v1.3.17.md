# Must You 1.3.17 · Windows 界面绘制与打包编辑页

下载 [Windows x64 压缩包](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.17/MustYou-1.3.17-windows-x64.zip)和[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.17/MustYou-1.3.17-corresponding-source.zip)。完整解压后运行 `gamelaucher_must_you.exe`。Android ARM64 使用 [1.3.12](https://github.com/nekobyran/gamelauncher/releases/tag/mustyou-rust-ui-v1.3.12)。

- 桌面矩形、圆角和圆形按前景亮度修正抗锯齿边缘。侧栏与弹窗的裁切轮廓采用四点采样。
- Windows 文字使用预计算的字形透明度表，相交的字形按顺序合成，减少边缘色差。
- 打包页修正弹窗上沿曲线、分隔线、展开箭头和开关。三条分隔线共 3,088 个像素全部与原版相同。

## Windows 界面对照

用本版正式程序重新采集 23 页。原版为同一环境下的 Flutter Windows 应用，显示缩放为 100%。逐像素比较 1280 × 820 客户区的 RGBA 四通道，保留联网封面和动态内容。

| 检查项 | 1.3.16 | 1.3.17 |
| --- | ---: | ---: |
| 打包编辑页相同像素 | 99.18588% | 99.96380% |
| 打包编辑页不同像素 | 8,545 | 380 |
| 主页相同像素 | 99.88300% | 100.00000% |
| 工程页相同像素 | 99.83451% | 99.99790% |
| 23 页整体相同像素 | 98.49556% | 98.73302% |
| 整体不同通道字节 | 953,369 | 840,899 |
| 配对控件边界相同 | 87 / 91 | 87 / 91 |
| 全屏逐像素相同 | 0 / 23 页 | 1 / 23 页 |

23 页共减少 57,325 个差异像素，每页都有改善。主页的 1,049,600 个像素全部相同。打包编辑页的 13 个配对控件边界全部相同，剩余差异每通道最多 1 个色阶。资源页原版有 7 张可见封面，本版有 15 张，整页一致率为 74.67226%。其余差异还包括部分设置项的排版和小数坐标。[查看逐页数据](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.17/verification/mustyou-ui-20261226/windows-alignment-v1.3.17.json)。

除主程序外，压缩包其余 14 个文件与 1.3.16 逐字节相同，包含 Wine 和 KRKR 空白模板以及五个引擎库。组合应用按 AGPL-3.0-only 分发，源码包含本版实际使用的 RustUI 和 Box64，各组件保留原许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。附件不含游戏、签名私钥或个人配置。