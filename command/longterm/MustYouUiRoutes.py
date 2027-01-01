"""Paired routes from an empty, Chinese Game Launcher profile."""
EMPTY_DOWNLOADS = "还没有下载。页面触发的下载会出现在这里，完成后再导入启动器库。"
EMPTY_HISTORY = "打包记录为空"

CATEGORIES = (
    ("外观", "跟随系统主题", "appearance"),
    ("性能", "帧率限制", "performance"),
    ("超分", "空间超分强度", "upscaling"),
    ("多方案插帧", "目标 FPS", "interpolation"),
    ("悬浮球", "悬浮球透明度", "floating"),
    ("屏幕翻译", "自动翻译", "translation"),
    ("虚拟按键", "启用虚拟按键", "virtual-controls"),
    ("触屏", "触屏模式", "touch"),
    ("Wine", "DirectX 翻译", "wine"),
    ("PC 引擎", "打开 PC 引擎设置", "pc-engine"),
)

# Routes entered after leaving the full settings screen.
SUBPAGES = (
    ("资源搜索", "资源搜索并发", "resource-settings"),
    ("返回", "完整设置", ""),
    ("引擎与外置应用状态", "重新检查", "engine-status"),
    ("关闭", "完整设置", ""),
    ("工程", "可打包游戏", ""),
    ("兼容性测试中心", "刷新历史运行", "compatibility"),
    ("返回", "可打包游戏", ""),
    ("资源", "下载管理", ""),
    ("下载管理", "刷新下载", "downloads"),
    ("返回", "下载管理", ""),
    ("主页", "打包游戏", ""),
    ("AI 工作台", "API 配置", "ai-workbench"),
)
