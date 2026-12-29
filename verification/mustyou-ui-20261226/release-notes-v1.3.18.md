# Must You 1.3.18 · Windows 外观与设置

下载 [Windows x64 压缩包](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.18/MustYou-1.3.18-windows-x64.zip)和[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.18/MustYou-1.3.18-corresponding-source.zip)。完整解压后运行 `gamelaucher_must_you.exe`。Android ARM64 使用 [1.3.12](https://github.com/nekobyran/gamelauncher/releases/tag/mustyou-rust-ui-v1.3.12)。

- Windows 11 22H2 及更新系统可在完整设置的外观页启用 Desktop Acrylic。开关按系统返回的结果显示状态。系统策略暂时阻止时可保留偏好或取消恢复。
- 修正 Windows 英文和中文混排的字重，按原版组件调整设置项图标、滑块数值间距、配色图标和文字大小标题。
- 在 Windows 11 build 26300 上实际操作正式程序。系统背景类型由默认值 0 变为亚克力 3，再变为关闭 1。启用后有 1,015,884 个像素发生变化。关闭后外观页全部 1,049,600 个像素恢复到启用前的状态。

## Windows 界面对照

同一环境的原版 Flutter 程序与本版正式程序均使用 100% 显示缩放。比较 1280 × 820 客户区全部 RGBA 通道，包含动态内容。

| 检查项 | 1.3.17 | 1.3.18 |
| --- | ---: | ---: |
| 打包编辑页相同像素 | 99.96380% | 99.96380% |
| 主页相同像素 | 100.00000% | 100.00000% |
| 外观页不同像素 | 6,986 | 1,170 |
| PC 引擎页不同像素 | 1,137 | 12 |
| 23 页整体相同像素 | 98.73302% | 98.83516% |
| 整体不同通道字节 | 840,899 | 766,697 |
| 配对控件边界相同 | 87 / 91 | 87 / 91 |

11 张设置页合计减少 19,187 个差异像素。资源页原版有 7 张可见封面，本版有 15 张。该页一致率为 75.19341%，联网内容变化也会影响结果。主页逐像素相同，打包编辑页 13 个控件边界全部相同，仍有 380 个像素存在色差。[查看逐页数据](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.18/verification/mustyou-ui-20261226/windows-alignment-v1.3.18.json)。

除主程序外，压缩包其余 14 个文件与 1.3.17 逐字节相同，包含 Wine 和 KRKR 空白模板以及五个引擎库。组合应用按 AGPL-3.0-only 分发，源码包含本版实际使用的 RustUI 和 Box64，各组件保留原许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。附件不含游戏、签名私钥或个人配置。