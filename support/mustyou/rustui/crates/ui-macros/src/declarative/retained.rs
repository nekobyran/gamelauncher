//! Public view methods whose receiver owns the component state.
//! Fields follow the method signature, independent of declaration order.
pub struct Call {
    pub module: &'static str,
    pub method: &'static str,
    pub keyed: bool,
    pub fields: &'static [&'static str],
}

pub fn lookup(name: &str) -> Option<Call> {
    let (module, method, keyed, fields): (_, _, _, &'static [&str]) = match name {
        "AppMasterDetailSelectionTransition" => {
            ("settings", "view", false, &["model", "child", "builder"])
        }
        "AppMasterDetailSelectionTile" => {
            ("settings", "view", true, &["model", "motion", "desktop"])
        }
        "AppIndependentPageRoute" => ("motion", "view", false, &["model", "frame", "child"]),
        "AppPixelSnappedSlideTransition" => (
            "motion",
            "view",
            true,
            &["model", "viewport", "dpr", "child"],
        ),
        "AppRouteMotion" => ("motion", "view", false, &["model", "child", "builder"]),
        "AppMasterDetailRouteTransition" => ("layouts", "view", true, &["model", "child"]),
        "AppNavigationPageStack" => (
            "layouts",
            "view_or_else",
            true,
            &[
                "model",
                "pages",
                "selected",
                "width",
                "height",
                "vertical",
                "reduce_motion",
                "on_error",
            ],
        ),
        "AppMotionSceneDemo" => ("motion", "view", true, &["model", "width"]),
        "AppWebView" => ("web_page", "view", true, &["model"]),
        "AppSettingsSectionCard" => ("settings", "view", true, &["model"]),
        "AppStaggeredFadeReveal" => ("card_morph", "view", true, &["model", "item_builder"]),
        "AppStartupOnboardingGate" => (
            "onboarding",
            "view",
            false,
            &["model", "host", "width", "height", "desktop"],
        ),
        "AppChoiceChip" | "AppFilterChip" => (
            "controls",
            "mount",
            true,
            &["model", "layout", "motion", "font"],
        ),
        "AppStandardListPage" => (
            "page_templates",
            "view",
            false,
            &["model", "desktop", "safe_top", "can_pop"],
        ),
        "AppBlankPage" => (
            "page_templates",
            "view",
            false,
            &["model", "desktop", "safe_top", "can_pop"],
        ),
        "AppMasterDetailSettingsPage" => (
            "page_templates",
            "view",
            false,
            &[
                "model",
                "window_width",
                "width",
                "height",
                "desktop",
                "safe_top",
                "can_pop",
                "rtl",
            ],
        ),
        "AppSettingsPage" => (
            "settings",
            "view",
            false,
            &["model", "desktop", "width", "safe_top", "can_pop"],
        ),
        "AppStartupOnboardingPage" => (
            "onboarding",
            "view",
            false,
            &["model", "width", "height", "desktop"],
        ),
        "AppDownloadHistoryPage" => (
            "download_history",
            "view",
            false,
            &[
                "model",
                "desktop",
                "wide",
                "rtl",
                "reduced_motion",
                "format_local_time",
            ],
        ),
        "AppWebPage" => ("web_page", "view", false, &["model", "width"]),
        "MultiWindowWorkspacePage" => ("multi_window", "view", false, &["model", "width"]),
        "AppSkillBrowser" => (
            "skill_browser",
            "view",
            false,
            &["model", "width", "height", "rtl"],
        ),
        "AppComponentRulesButton" => ("rules", "view", false, &["model"]),
        "AppPluginRulesButton" => ("rules", "view", false, &["model"]),
        "AppAppearancePaletteSetting" => ("appearance", "view", false, &["model", "width"]),
        "AppAppearanceDialogSetting" => (
            "appearance",
            "list_tile",
            false,
            &["model", "width", "text_scale", "compact"],
        ),
        "AppWindowsShell" => ("window_shell", "view", false, &["model", "child"]),
        "AppAdaptiveConversationSidebar" => (
            "conversation",
            "view",
            false,
            &["model", "width", "height", "desktop", "rtl", "detail"],
        ),
        "AppPinnedMultiSelectLayout" => (
            "layouts",
            "view",
            false,
            &["model", "child", "desktop", "rtl"],
        ),
        "AppAdaptiveMultiSelectActionBar" => {
            ("layouts", "bar_view", false, &["model", "desktop", "rtl"])
        }
        "AppCategoryBar" => (
            "layouts",
            "view",
            false,
            &["model", "desktop", "max_label_height", "rtl", "actions"],
        ),
        "AppPagedProjectList" => (
            "layouts",
            "view",
            false,
            &["model", "items", "available_width", "bounded_height", "rtl"],
        ),
        "AppSidebarLayout" => (
            "sidebar",
            "view",
            false,
            &[
                "model",
                "header",
                "sidebar",
                "child",
                "window_width",
                "width",
                "height",
                "desktop",
                "measured_header_height",
            ],
        ),
        "AppSidebarMasterDetailLayout" => (
            "sidebar",
            "view",
            false,
            &[
                "model",
                "sidebar",
                "detail",
                "window_width",
                "width",
                "height",
                "desktop",
            ],
        ),
        "AppConsistentSize" => (
            "consistent_size",
            "view",
            false,
            &["model", "child", "width_px", "height_px"],
        ),
        "AppResponsiveGrid" => (
            "layouts",
            "view",
            true,
            &["model", "children", "item_sizing", "options"],
        ),
        "AppVideoPlayer" => ("media", "view", true, &["model", "options"]),
        "AppMaterialDialog" => (
            "controls",
            "view",
            true,
            &[
                "model", "size", "metrics", "icon", "title", "content", "actions",
            ],
        ),
        "AppMaterialDialogModal" => (
            "controls",
            "mount",
            true,
            &["model", "host", "child", "viewport", "content"],
        ),
        "AppRulesEditor" => (
            "rules",
            "view",
            false,
            &[
                "model",
                "controller",
                "width",
                "height",
                "desktop",
                "safe_top",
                "can_pop",
                "rtl",
            ],
        ),
        "AppVerticalSplitRatioHandle" => (
            "layouts",
            "view",
            true,
            &[
                "model",
                "height",
                "semantic_label",
                "colors",
                "reduce_motion",
            ],
        ),
        "AppAdaptiveActionMenu" => ("action_menu", "trigger_view", true, &["model", "label"]),
        "AppAnchoredDropdown" => (
            "controls",
            "custom_trigger_view",
            false,
            &["model", "options", "child"],
        ),
        "AppMaterialNameDialog" => ("controls", "mount", true, &["model", "host", "viewport"]),
        "AppMaterialTextInputDialog" => ("controls", "mount", true, &["model", "host", "viewport"]),
        "AppTextScaleSetting" => (
            "theme",
            "view",
            false,
            &["model", "width", "text_scale", "rtl", "desktop", "measure"],
        ),
        "AppMusicPlayer" => (
            "media",
            "view_measured",
            true,
            &["model", "bounds", "options", "measure"],
        ),
        "AppAdaptiveNavigationView" => (
            "layouts",
            "pages_or_else",
            false,
            &[
                "model",
                "viewport",
                "selected",
                "destinations",
                "pages",
                "on_error",
            ],
        ),
        "AppWindowTitleBarSemantics" => ("controls", "semantic_view", false, &["model"]),
        "WindowChromeSemantics" => ("window_shell", "semantic_view", false, &["model"]),
        "AppLiquidGlassBottomBarSemantics" => (
            "liquid_glass",
            "semantic_view",
            true,
            &["model", "viewport", "safe_bottom", "text_scale", "rtl"],
        ),
        "AppLiquidGlassPageOverlay" => (
            "liquid_glass",
            "overlay_for_viewport",
            true,
            &["model", "viewport", "safe_bottom", "text_scale", "rtl"],
        ),
        _ => return None,
    };
    Some(Call {
        module,
        method,
        keyed,
        fields,
    })
}
