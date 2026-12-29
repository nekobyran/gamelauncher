# Must You 1.3.19 · Windows 打包弹窗与窄栏布局

下载 [Windows x64 压缩包](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.19/MustYou-1.3.19-windows-x64.zip)和[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.19/MustYou-1.3.19-corresponding-source.zip)。完整解压后运行 `gamelaucher_must_you.exe`。Android ARM64 使用 [1.3.12](https://github.com/nekobyran/gamelauncher/releases/tag/mustyou-rust-ui-v1.3.12)。

- 修正打包弹窗阴影的模糊顺序和采样权重。13 个配对控件边界均与原版一致，仍有 372 个像素相差一个色阶。
- 窄栏按钮按实际可用宽度换行，修正兼容性实验室的禁用输入框、下拉箭头和中文省略号。
- 匹配引擎状态、兼容性实验室和 AI 工作台分组标题的字重。配色选项和 AI 快捷操作按 Flutter RawChip 的 Material 与 Ink 两层绘制边框。

## Windows 界面对照

使用同一环境下的原版 Flutter 程序和本版正式程序，按 100% 显示缩放比较 1280 × 820 客户区全部 RGBA 通道。固定基准保留原版的联网加载状态。

| 检查项 | 1.3.18 | 1.3.19 |
| --- | ---: | ---: |
| 打包编辑页相同像素 | 99.96380% | 99.96456% |
| 主页相同像素 | 100.00000% | 100.00000% |
| 外观页不同像素 | 1,170 | 164 |
| 兼容性实验室不同像素 | 4,845 | 49 |
| AI 工作台不同像素 | 3,339 | 581 |
| 23 页整体相同像素 | 98.83516% | 98.88716% |
| 整体不同通道字节 | 766,697 | 730,055 |
| 配对控件边界相同 | 87 / 91 | 87 / 91 |

6 页合计减少 12,554 个差异像素，另外 17 页的差异数不变。主页逐像素一致。翻译、引擎状态和 AI 配置仍有 4 个控件的原始边界不完全相同。

固定基准的资源页有 7 张可见封面，本版有 15 张，整页一致率为 75.19341%。另行使用原版的“重新读取资源库”按钮刷新一次，封面从 7 张增至 15 张，82 个字段名称相同，边界变化均小于 0.001 像素。两版均加载 15 张封面时，资源页一致率为 92.21808%，23 页整体为 99.62737%。两组结果都保留完整画面。[查看逐页数据](https://github.com/nekobyran/gamelauncher/blob/mustyou-rust-ui-v1.3.19/verification/mustyou-ui-20261226/windows-alignment-v1.3.19.json)。

除主程序外，压缩包其余 14 个文件与 1.3.18 逐字节相同，包含 Wine 和 KRKR 空白模板以及五个引擎库。组合应用按 AGPL-3.0-only 分发，源码包含本版实际使用的 RustUI 和 Box64，各组件保留原许可。[KRKR 1.2.0 对应源码](https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0)随引擎发布。附件不含游戏、签名私钥或个人配置。