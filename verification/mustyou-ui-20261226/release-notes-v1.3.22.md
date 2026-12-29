# Must You 1.3.22 · Windows 打包编辑页与控件绘制

下载 [Windows x64 压缩包](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.22/MustYou-1.3.22-windows-x64.zip)和[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.22/MustYou-1.3.22-corresponding-source.zip)。完整解压后运行 `gamelaucher_must_you.exe`。Android ARM64 使用 [1.3.21](https://github.com/nekobyran/gamelauncher/releases/tag/mustyou-rust-ui-v1.3.21)。

- 打包弹窗的阴影与裁切共用四重采样，修正圆角边缘和遮罩叠加时的取整顺序。
- 按 Flutter 原版的主题表面色绘制禁用开关滑块，并对齐下载页的状态和操作图标。

## Windows 界面对照

在相同环境中运行原版 Flutter 程序和本版正式程序，按 100% 显示缩放比较 1280 × 820 客户区的全部 RGBA 通道。固定基准中原版显示 7 张封面，迁移版显示 15 张。另一组使用原版“重新读取资源库”按钮刷新一次后的画面，两版均显示 15 张封面。两组比较均不裁掉联网内容。

| 检查项 | 1.3.20 | 1.3.22 |
| --- | ---: | ---: |
| 固定基准下资源页相同像素 | 78.54106% | 78.60318% |
| 固定基准下 23 页整体相同像素 | 99.03271% | 99.05007% |
| 封面齐全时资源页相同像素 | 99.12910% | 99.21561% |
| 封面齐全时 23 页整体相同像素 | 99.92784% | 99.94627% |
| 打包编辑页相同像素 | 99.96456% | 99.99933% |
| 原始控件边界相同 | 87 / 91 | 87 / 91 |

封面齐全时，23 页共 24,140,800 个像素，差异由 17,419 个减少到 12,972 个，其中资源页有 8,233 个。主页、PC 引擎和资源设置页逐像素相同。打包编辑页 13 个控件边界均相同，仍有 7 个像素相差一个色阶。翻译、引擎状态和 AI 配置共 4 个控件的边界存在小数差异。[查看逐页数据](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.22/verification/mustyou-ui-20261226/windows-alignment-v1.3.22.json)。

除主程序外，压缩包其余 14 个文件与 1.3.20 逐字节相同，包含 Wine 和 KRKR 空白模板以及五个引擎库。组合应用按 AGPL-3.0-only 分发，源码包含本版实际使用的 RustUI 和 Box64，各组件保留原许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。附件不含游戏、签名私钥或个人配置。