# Must You 1.3.27 · 标准设置页面 1

下载 [Windows x64](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.27/MustYou-1.3.27-windows-x64.zip)、[Android ARM64](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.27/MustYou-1.3.27-android-arm64-v8a.apk) 或[对应源码](https://github.com/nekobyran/gamelauncher/releases/download/mustyou-rust-ui-v1.3.27/MustYou-1.3.27-corresponding-source.zip)。Windows 请完整解压，保留同目录的 `packaging-shell`，再打开 `gamelaucher_must_you.exe`。

## 设置

从导航栏选择「设置」即可进入 RustUI 标准设置页面 1。宽屏左侧列出分类，右侧显示详情。切换时详情渐隐，主列表保留在原处。窄屏先显示分类，点选后进入详情，返回时保留列表的滚动位置。

- 11 个分类保留原有设置值。桌面端可通过搜索筛选分类，点清空按钮恢复全部入口。
- 「其他」中可以进入资源搜索、引擎与外置应用状态、运行组件。引擎、模型和打包壳仍由运行组件管理。
- 在「外观」中可以调整页面切换动画和顶层页面动画。开启「减少动画」可跳过过渡。

## 本机 OCR 图片实测

在「屏幕翻译」中保存一项本机 OCR 配置，选择「图片实测」，再选择包含文字的图片。识别在本机进行，识别出的文字会发送给该配置指定的翻译服务。预览按识别到的位置覆盖原文，并列出原文与译文。Windows 显示系统识别语言，Android 显示识别模型所用文字体系。

## 输入与验证

嵌入式 KRKR 的虚拟组合键按顺序按下，逆序释放。补充翻页、插入、起止位置及数字小键盘 1 至 7 等按键映射。Caps Lock 在现有接口中无法与左 Alt 独立区分，未将它误映射成 Alt。

Windows 验证了 11 个设置分类、窄屏返回、窗口拉宽后保留选择、管理入口和图片实测。系统 OCR 识别到 4 个文字框，译文由本机测试服务提供。Android 窄屏交互在 API 31 的 x86_64 测试宿主验证。此处的交互记录不代表 ARM64 真机运行结果，也不沿用旧版设置页的像素得分。