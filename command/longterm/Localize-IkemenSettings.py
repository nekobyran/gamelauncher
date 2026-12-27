"""Localize the settings UI in an existing Ikemen GO 1.0.0 Windows bundle.

Source: https://github.com/ikemen-engine/Ikemen-GO/tree/v1.0.0
The upstream engine and Lua scripts are MIT licensed. Keep the bundle's
LICENSES.txt, including the Ikemen GO copyright and permission notice.
The existing Mugen Vore Cute font is distributed under SIL OFL 1.1; retain
font/OFL-ZCOOL-KuaiLe.txt and font/OFL-Noto-Sans-SC.txt in the bundle.

Only UI strings, fonts and key-value presentation are changed. Settings,
key codes, the unbound-key sentinel and menu ordering remain untouched.
"""

from pathlib import Path
import sys


OPTIONS_LOCALIZATION = r'''
-- Settings localization for Ikemen GO v1.0.0.
local zhOption = motif.option_info
motif.languages = {zh = '简体中文'}
local zhLabels = {
    menugame='游戏设置', language='语言', difficulty='难度', roundtime='时间限制',
    lifemul='生命值', singlevsteamlife='单人对队伍生命值', gamespeed='游戏速度',
    roundsnumsingle='单人获胜局数', maxdrawgames='最多平局数', credits='续关次数',
    aipalette='街机配色', aisurvivalpalette='生存配色', airamping='AI难度递增',
    quickcontinue='快速续关', autoguard='自动防御', dizzy='眩晕', guardbreak='防御崩溃',
    redlife='红血', teamduplicates='队伍角色可重复', teamlifeshare='队伍共享生命',
    teampowershare='队伍共享能量', menutag='换人模式设置', roundsnumtag='换人获胜局数',
    losekotag='队友被击败即输', mintag='换人最少人数', maxtag='换人最多人数',
    menusimul='同时模式设置', roundsnumsimul='同时获胜局数', losekosimul='队员被击败即输',
    minsimul='同时最少人数', maxsimul='同时最多人数', menuturns='轮流模式设置',
    turnsrecoverybase='轮流基础回复', turnsrecoverybonus='轮流额外回复',
    minturns='轮流最少人数', maxturns='轮流最多人数',
    menuvideo='画面设置', renderer='渲染器', resolution='分辨率', customres='自定义',
    fullscreen='全屏', vsync='垂直同步', aspectratio='宽高比', defaultaspect='默认',
    stageaspect='场景', customaspect='自定义', keepaspect='保持宽高比',
    windowscalemode='窗口缩放方式', msaa='多重采样抗锯齿', shaders='着色器',
    noshader='不使用', model='3D模型设置', enablemodel='3D模型', enablemodelshadow='阴影',
    menuaudio='音频设置', mastervolume='总音量', bgmvolume='背景音乐音量',
    sfxvolume='音效音量', audioducking='音量自动压低', stereoeffects='立体声音效',
    panningrange='声像范围', menuinput='输入设置', keyboard='键盘设置',
    gamepad='手柄设置', inputdefault='恢复默认', menuengine='引擎设置',
    players='玩家人数', debugkeys='调试按键', debugmode='调试模式',
    vsscreenloading='对战画面加载', turnsloading='轮流模式加载',
    menunetplay='联机设置', portchange='端口设置', rollbackport='回滚端口（UDP）', netcode='网络同步方式',
    framedelay='回滚帧延迟', default='恢复默认设置', savereturn='保存并返回',
    ['return']='不保存并返回', back='返回',
}
for _, suffix in ipairs(zhOption.menu.itemname_order) do
    local leaf = suffix:match('[^_]+$')
    if zhLabels[leaf] then zhOption.menu.itemname[suffix] = zhLabels[leaf] end
end
zhOption.title.text = '设置'
local zhValues = {
    none='无限', random='随机', default='默认', presskey='请按键', yes='是', no='否',
    enabled='启用', disabled='关闭', on='开', off='关',
    normal='正常', slow='慢 %i', fast='快 %i',
    bilinear='双线性', nearest='最近邻', rollbacknetcode='回滚', delaynetcode='延迟',
}
for key, value in pairs(zhValues) do zhOption.menu.valuename[key] = value end
local zhKeys = {
    configall='全部设置', up='上', down='下', left='左', right='右', start='开始',
    menu='菜单', rumble='震动', back='返回', page='翻页',
}
for key, value in pairs(zhKeys) do
    if zhOption.keymenu.itemname[key] ~= nil then zhOption.keymenu.itemname[key] = value end
end
zhOption.keymenu.p1.playerno.text = '玩家 %i'
zhOption.keymenu.p2.playerno.text = '玩家 %i'
zhOption.textinput.text.port = '输入主机端口，例如 7500。\\n按 Enter 确定，Esc 取消。'
zhOption.textinput.text.reswidth = '输入屏幕宽度。\\n按 Enter 确定，Esc 取消。'
zhOption.textinput.text.resheight = '输入屏幕高度。\\n按 Enter 确定，Esc 取消。'
zhOption.textinput.text.aspectwidth = '输入宽高比的宽度。\\n按 Enter 确定，Esc 取消。'
zhOption.textinput.text.aspectheight = '输入宽高比的高度。\\n按 Enter 确定，Esc 取消。'

-- The default menus use a 320x240 coordinate space and 12-14px rows.
local zhSettingsFont = fontNew('font/zh-ui-small.def', 30)
for _, style in ipairs({
    zhOption.title,
    zhOption.menu.item, zhOption.menu.item.active, zhOption.menu.item.selected,
    zhOption.menu.item.selected.active, zhOption.menu.item.value,
    zhOption.menu.item.value.active, zhOption.menu.item.value.conflict,
    zhOption.menu.item.info, zhOption.menu.item.info.active,
    zhOption.keymenu.item, zhOption.keymenu.item.active, zhOption.keymenu.item.selected,
    zhOption.keymenu.item.selected.active, zhOption.keymenu.item.value,
    zhOption.keymenu.item.value.active, zhOption.keymenu.item.value.conflict,
    zhOption.keymenu.item.info, zhOption.keymenu.item.info.active,
    zhOption.keymenu.p1.playerno, zhOption.keymenu.p2.playerno, zhOption.textinput,
}) do
    textImgSetFont(style.TextSpriteData, zhSettingsFont)
    textImgSetScale(style.TextSpriteData, 1/3, 1/3)
end

local zhWarningTitle = textImgNew()
textImgSetFont(zhWarningTitle, zhSettingsFont)
textImgSetLocalcoord(zhWarningTitle, 320, 240)
textImgSetWindow(zhWarningTitle, 0, 0, 320, 240)
textImgSetScale(zhWarningTitle, 1/3, 1/3)
textImgSetAlign(zhWarningTitle, 0)
textImgSetPos(zhWarningTitle, 159, 19)
textImgSetColor(zhWarningTitle, 255, 255, 255)
textImgSetText(zhWarningTitle, '提示')
local zhWarnings = {
    reload='部分设置需要重启游戏。\\n按任意键退出程序。',
    noreload='部分设置需要重启游戏。\\n按任意键继续。',
    keys='检测到按键冲突。\\n每个按键只能分配一次。\\n\\n按任意键继续，按 Esc 恢复。',
    pad='未检测到手柄。\\n请检查手柄是否已连接。',
    shaders='未检测到外部 OpenGL 着色器。\\n支持 .vert 和 .frag 文件。\\n加载目录：./external/shaders',
}
local function zhSettingsWarning(kind)
    return main.f_warning(zhWarnings[kind], zhOption, motif.optionbgdef,
        nil, zhWarningTitle, zhOption.textinput.TextSpriteData)
end

-- Only translate the rendered key name, never the stored SDL key or sentinel.
local zhKeyNames = {
    ['Not used']='未使用', UP='上', DOWN='下', LEFT='左', RIGHT='右',
    SPACE='空格', RETURN='回车', ESCAPE='Esc', TAB='Tab', BACKSPACE='退格',
    DELETE='删除', INSERT='插入', HOME='Home', END='End', PAGEUP='上页', PAGEDOWN='下页',
    CAPSLOCK='大写锁定', PRINTSCREEN='截屏', SCROLLLOCK='滚动锁定', PAUSE='暂停',
    NUMLOCKCLEAR='数字锁定', MENU='菜单', QUOTE='引号', COMMA='逗号', MINUS='减号',
    PERIOD='句点', SLASH='斜杠', SEMICOLON='分号', EQUALS='等号',
    LBRACKET='左方括号', BACKSLASH='反斜杠', RBRACKET='右方括号', BACKQUOTE='反引号',
    LSHIFT='左Shift', RSHIFT='右Shift', LCTRL='左Ctrl', RCTRL='右Ctrl',
    LALT='左Alt', RALT='右Alt', LGUI='左Win', RGUI='右Win',
    BACK='返回', START='开始', KP_ENTER='小键盘回车', KP_PERIOD='小键盘句点',
    KP_DIVIDE='小键盘除号', KP_MULTIPLY='小键盘乘号', KP_MINUS='小键盘减号',
    KP_PLUS='小键盘加号', KP_EQUALS='小键盘等号',
}
for i = 0, 9 do zhKeyNames['KP_' .. i] = '小键盘' .. i end
'''


PAUSE_LOCALIZATION = r'''
-- Pause settings localization for Ikemen GO v1.0.0.
local zhPauseFont = fontNew('font/zh-ui-small.def', 30)
local zhPauseLabels = {
    back='返回', menuinput='按键设置', keyboard='键盘设置', gamepad='手柄设置',
    inputdefault='恢复默认', menutraining='训练设置', dummycontrol='对手控制',
    ailevel='AI等级', dummymode='对手状态', guardmode='防御模式',
    fallrecovery='倒地受身', distance='距离', buttonjam='按键连打',
    commandlist='招式表', characterchange='更换角色', exit='退出游戏',
    reset='重置本局', reload='重新对战',
}
for _, sec in ipairs({motif.pause_menu.pause_menu, motif.pause_menu.training_pause_menu}) do
    sec.title.text = '暂停'
    for _, suffix in ipairs(sec.menu.itemname_order) do
        local leaf = suffix:match('[^_]+$')
        if suffix == 'back' then
            sec.menu.itemname[suffix] = '继续'
        elseif zhPauseLabels[leaf] then
            sec.menu.itemname[suffix] = zhPauseLabels[leaf]
        end
    end
    for _, style in ipairs({sec.title, sec.menu.item, sec.menu.item.active,
        sec.menu.item.selected, sec.menu.item.selected.active,
        sec.menu.item.value, sec.menu.item.value.active}) do
        textImgSetFont(style.TextSpriteData, zhPauseFont)
        textImgSetScale(style.TextSpriteData, 1/3, 1/3)
    end
    if sec.movelist ~= nil then
        sec.movelist.title.text = '%s  招式表'
        sec.movelist.text.text = '未找到招式表。'
        for _, style in ipairs({sec.movelist.title, sec.movelist.text}) do
            textImgSetFont(style.TextSpriteData, zhPauseFont)
            textImgSetScale(style.TextSpriteData, 1/3, 1/3)
        end
    end
end
local zhTrainingValues = {
    dummycontrol_cooperative='配合', dummycontrol_ai='电脑', dummycontrol_manual='手动',
    dummymode_stand='站立', dummymode_crouch='蹲下', dummymode_jump='跳跃',
    dummymode_wjump='落下时跳', guardmode_none='不防御', guardmode_auto='自动',
    guardmode_all='全部', guardmode_random='随机', fallrecovery_none='不受身',
    fallrecovery_ground='地面', fallrecovery_air='空中', fallrecovery_random='随机',
    distance_any='不限', distance_close='近', distance_medium='中', distance_far='远',
    buttonjam_none='无', buttonjam_s='开始',
}
for key, value in pairs(zhTrainingValues) do
    motif.pause_menu.training_pause_menu.menu.valuename[key] = value
end
'''


def replace_once(text, old, new):
    count = text.count(old)
    if count != 1:
        raise ValueError(f"Expected one occurrence of {old!r}, found {count}")
    return text.replace(old, new, 1)


def localize(root):
    options_path = root / 'external/script/options.lua'
    pause_path = root / 'external/script/menu.lua'
    options = options_path.read_text(encoding='utf-8')
    pause = pause_path.read_text(encoding='utf-8')

    options = replace_once(options, 'local options = {}', 'local options = {}\n' + OPTIONS_LOCALIZATION)
    options = replace_once(options, "modifyGameOption('Config.Language', \"en\")",
                           "modifyGameOption('Config.Language', \"zh\")")
    pause = replace_once(pause, 'local menu = {}', 'local menu = {}\n' + PAUSE_LOCALIZATION)
    for kind in ('reload', 'noreload', 'keys', 'pad', 'shaders'):
        original = f'main.f_warning(motif.warning_info.text.text.{kind}, motif.option_info, motif.optionbgdef)'
        count = options.count(original)
        expected = {'reload': 1, 'noreload': 2, 'keys': 1, 'pad': 2, 'shaders': 1}[kind]
        if count != expected:
            raise ValueError(f'Expected {expected} {kind} warning calls, found {count}')
        options = options.replace(original, f"zhSettingsWarning('{kind}')")

    options = replace_once(
        options, "return sfs or gameOption('Config.Language')",
        "return ({en='英语', ja='日语', zh='简体中文'})[gameOption('Config.Language')] "
        "or sfs or gameOption('Config.Language')",
    )
    options = replace_once(
        options, "return gameOption('Video.RenderMode')",
        "return ({gl33='OpenGL 3.3', gles32='OpenGL ES 3.2', vk13='Vulkan 1.3'})"
        "[gameOption('Video.RenderMode')] or gameOption('Video.RenderMode')",
    )

    # Conflict detection must still see the original key name.
    anchor = '\t\t\ttable.insert(list, row)'
    presentation = (
        "\t\t\tif t_btnEnabled[base.itemname] and row.vardisplay ~= nil then\n"
        "\t\t\t\trow.vardisplay = zhKeyNames[tostring(row.vardisplay)] or row.vardisplay\n"
        "\t\t\tend\n"
    )
    options = replace_once(options, anchor, presentation + anchor)
    options_path.write_text(options, encoding='utf-8', newline='\n')
    pause_path.write_text(pause, encoding='utf-8', newline='\n')
    print('Ikemen GO settings localization applied.')


if __name__ == '__main__':
    localize(Path(sys.argv[1]))
