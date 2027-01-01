//! Route composition and application overlays.
use super::*;

impl LauncherApp {
    pub(super) fn render(&mut self) -> View {
        #[cfg(windows)]
        {
            self.settings_ui.acrylic.dpi = (self.scale * 96.0).round() as u32;
        }
        let theme_config = self.theme_config();
        let mut theme = Theme::new(theme_config);
        theme.device_pixel_ratio = self.scale;
        let reduce_motion = self.state.settings.reduce_motion;
        // WindowApp receives the physical window dimensions. RustUI lays out
        // controls in logical pixels; only the engine surface uses raw pixels.
        let width = (f64::from(self.viewport.width) / self.scale).max(1.0);
        let height = (f64::from(self.viewport.height) / self.scale).max(1.0);
        #[cfg(windows)]
        let height = if !self.fullscreen && let Some(shell) = &self.desktop_shell {
            (height - shell.inset()).max(1.0)
        } else {
            height
        };
        let view = self.window_content(width, height, &theme, reduce_motion);
        #[cfg(windows)]
        if !self.fullscreen && let Some(shell) = &self.desktop_shell {
            return shell.wrap(view, width, height);
        }
        view
    }

    fn window_content(&mut self, width: f64, height: f64, theme: &Theme, reduce_motion: bool) -> View {
        if let Some(launch) = self.game_launch.as_mut() {
            return launch.view(
                width as f32,
                height as f32,
                theme,
                &mut self.font,
                reduce_motion,
            );
        }
        let route = self.route_key();
        let view = self.render_content(width, height, theme, reduce_motion);
        let surface = Some(theme.color(ColorRole::Surface).to_rgba8());
        #[cfg(windows)]
        let surface = surface.filter(|_| !self.settings_ui.acrylic.active());
        self.routes.show(
            route,
            view,
            Size::new(width as f32, height as f32),
            self.scale,
            surface,
            reduce_motion,
            &self.state.settings.top_route_animation_style,
        )
    }

    fn render_content(
        &mut self,
        width: f64,
        height: f64,
        theme: &Theme,
        reduce_motion: bool,
    ) -> View {
        let mut insets = self.system_insets;
        if let Some(bottom) = self.ime_visible_bottom {
            insets.bottom = insets.bottom.max(height - bottom);
        }
        let usable = insets.content_rect(width, height, None);
        let size = Size::new(
            usable.width().max(1.0) as f32,
            usable.height().max(1.0) as f32,
        );
        let dialog_viewport = rustui::flutterdesign::controls::AppDialogViewport {
            safe_top: insets.top as f32,
            safe_bottom: insets.bottom as f32,
            safe_left: insets.left as f32,
            safe_right: insets.right as f32,
            size: Size::new(width as f32, height as f32),
            ..Default::default()
        };
        if let Some(page) = self.pushed_page(size, theme, reduce_motion) {
            let host = safe_content(page, usable, width, height);
            #[cfg(windows)]
            let host = {
                let mut host = host;
                if self.settings_ui.acrylic.active() {
                    crate::settings_ui::windows_acrylic::page_background(&mut host);
                }
                host
            };
            return match self.ai_workbench.as_ref() {
                Some(ai) => ai.mount_dialog(host, dialog_viewport, theme, &mut self.font),
                None => host,
            };
        }
        let navigation = &mut self.navigation;
        // The top route has its own preference. Keep the rail and bottom bar
        // in place while the shared page stack animates the selected content.
        navigation.view.page_transition = match self.state.settings.page_switch_animation_style.as_str() {
            "fade" => AppNavigationPageTransition::Fade,
            "scale" => AppNavigationPageTransition::Scale,
            _ => AppNavigationPageTransition::FlutterDesignReference,
        };
        let selected = section_index(self.state.section);
        let icons = [
            (MaterialIcon::HomeOutlined, MaterialIcon::HomeRounded),
            (
                MaterialIcon::Inventory2Outlined,
                MaterialIcon::Inventory2Rounded,
            ),
            (
                MaterialIcon::CloudDownloadOutlined,
                MaterialIcon::CloudDownloadRounded,
            ),
            (MaterialIcon::TuneOutlined, MaterialIcon::TuneRounded),
        ];
        let mut label_height = 0.0_f64;
        let destinations: [AppNavigationDestination; 4] = std::array::from_fn(|index| {
            let (size, format) = if crate::game_launcher_layout::DESKTOP_LAYOUT {
                (
                    13.0,
                    AppAdaptiveNavigationView::desktop_label_format(false, index == selected),
                )
            } else {
                (12.0, AppAdaptiveNavigationView::mobile_label_format(None))
            };
            let size = measure_styled(
                &mut self.font,
                theme,
                DESTINATIONS[index].0,
                size,
                None,
                Some(format),
            );
            label_height = label_height.max(f64::from(size.height));
            AppNavigationDestination {
                key: DESTINATIONS[index].1.into(),
                label: DESTINATIONS[index].0.into(),
                icon: icon(&format!("nav.icon.{index}.normal"), icons[index].0),
                selected_icon: icon(&format!("nav.icon.{index}.selected"), icons[index].1),
                label_width: f64::from(size.width),
            }
        });
        navigation.view.title = "Game Launcher".into();
        navigation.view.show_title = true;
        navigation.view.app_icon = Some(
            icon("nav.app-icon", MaterialIcon::SportsEsportsOutlined).with_semantics_excluded(),
        );
        let quick_format = AppAdaptiveNavigationView::desktop_label_format(false, false);
        let quick_label_width = |font: &mut CpuRenderer, label: &str| {
            let size = measure_styled(font, theme, label, 13.0, None, Some(quick_format));
            f64::from(size.width)
        };
        let add_width = quick_label_width(&mut self.font, "添加游戏");
        let official_width = quick_label_width(&mut self.font, "开源游戏库");
        navigation.view.quick_actions = vec![
            rustui::flutterdesign::layouts::AppNavigationQuickAction {
                key: "nav.quick.add-game".into(),
                label: "添加游戏".into(),
                label_width: add_width,
                icon: icon("nav.quick.add-game.icon", MaterialIcon::Add),
            },
            rustui::flutterdesign::layouts::AppNavigationQuickAction {
                key: "nav.quick.official-games".into(),
                label: "开源游戏库".into(),
                label_width: official_width,
                icon: icon(
                    "nav.quick.official-games.icon",
                    MaterialIcon::CollectionsBookmarkOutlined,
                ),
            },
        ];
        let viewport = AppNavigationViewport {
            width,
            height,
            window_width: width,
            desktop: crate::game_launcher_layout::DESKTOP_LAYOUT,
            landscape: width > height,
            reduce_motion: theme.config.reduce_motion,
            dark: theme.config.dark,
            text_scale: f64::from(theme.config.text_scale),
            measured_label_height: label_height,
            safe_top: insets.top,
            safe_bottom: insets.bottom,
            safe_left: insets.left,
            safe_right: insets.right,
            ..AppNavigationViewport::default()
        };
        let pages = destinations
            .each_ref()
            .map(|destination| View::group(format!("launcher.page.{}", destination.key), []));
        navigation
            .view
            .update(
                viewport,
                selected,
                &destinations,
                AppNavigationContent::Pages(&pages),
            )
            .expect("valid navigation destinations");
        let frame = navigation.view.frame();
        let body_width = (width - frame.sidebar_width).max(1.0);
        let body_height = (height - frame.bottom_height).max(1.0);
        let mut content_insets = insets;
        if frame.bottom_height > 0.0 {
            content_insets.bottom = 0.0;
        }
        if frame.sidebar_width > 0.0 {
            content_insets.left = 0.0;
        }
        let body = content_insets.content_rect(body_width, body_height, None);
        let content_width = body.width().max(1.0) as f32;
        let content_height = body.height().max(1.0) as f32;
        self.home.system_insets = insets;
        self.home.set_packaging(self.package_job_receiver.is_some());
        self.home.set_scale_factor(self.scale);
        self.home
            .set_content_origin((frame.sidebar_width + body.x0) as f32, body.y0 as f32);
        // Like Flutter's AppAdaptiveNavigationBar.pages, keep both sides of
        // a transition mounted. The stack owns opacity, travel and input.
        let base = navigation
            .view
            .lazy_pages(&destinations, &pages, |index| {
                let section = index_to_section(index);
                let content = match section {
                    Section::Home => self.home.view(
                        &self.state,
                        content_width,
                        content_height,
                        theme,
                        &mut self.font,
                    ),
                    Section::Projects => ui::content(
                        section,
                        &self.state,
                        content_width,
                        content_height,
                        &self.package_tasks,
                    ),
                    Section::Resources => self.resources_ui.view_page(
                        &self.resources,
                        content_width,
                        content_height,
                        theme,
                        &mut self.font,
                        reduce_motion,
                        self.scale,
                    ),
                    Section::Settings => {
                        self.settings_ui.view_page(
                            content_width, content_height, theme, &mut self.font,
                            &self.state.settings, reduce_motion,
                        )
                    }
                };
                let mut content = safe_content(content, body, body_width, body_height);
                if content.key == "launcher-safe-content" {
                    content.key = format!("{}:safe", pages[index].key);
                }
                #[cfg(windows)]
                if self.settings_ui.acrylic.active() {
                    crate::settings_ui::windows_acrylic::page_background(&mut content);
                }
                View::group(pages[index].key.clone(), [content])
            })
            .expect("navigation pages match the four destinations");
        #[cfg(windows)]
        let base = {
            let mut base = base;
            if self.settings_ui.acrylic.active() {
                for child in &mut base.children {
                    if child.key.ends_with(":rail") {
                        child.surface_alpha = Some(0.72);
                    }
                }
            }
            base
        };
        if let Some(editor) = self.package_editor.as_mut() {
            editor.system_insets = insets;
            let view = editor.mount(
                base,
                &self.state,
                width as f32,
                height as f32,
                theme,
                &mut self.font,
                reduce_motion,
            );
            return editor.mount_overlay(
                view,
                width as f32,
                height as f32,
                theme,
                &mut self.font,
                reduce_motion,
            );
        }
        if self.state.section == Section::Settings
            && matches!(
                self.settings_route,
                SettingsRoute::Root | SettingsRoute::PcEngine
            ) && self.engine_status.is_none()
        {
            let mounted = self.settings_ui.mount_overlay(
                base,
                width as f32,
                height as f32,
                theme,
                &mut self.font,
                theme.config.reduce_motion,
            );
            return self.settings_ui.mount_dialog(
                mounted,
                width as f32,
                height as f32,
                theme,
                &mut self.font,
            );
        }
        if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::VirtualControls
        {
            if let Some(ui) = self.virtual_controls.as_mut() {
                return ui.mount_overlays(
                    base,
                    width as f32,
                    height as f32,
                    theme,
                    &mut self.font,
                    theme.config.reduce_motion,
                );
            }
            return base;
        }
        if self.state.section == Section::Home
            && let Some(picker) = self.game_source_picker.as_mut()
        {
            picker.system_insets = insets;
            picker.view(base, width as f32, height as f32, theme, &mut self.font)
        } else if self.state.section == Section::Home && self.home.has_overlay() {
            self.home.mount_overlays(
                base,
                width as f32,
                height as f32,
                theme,
                &mut self.font,
                &self.state,
            )
        } else if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::Root
            && let Some(status) = self.engine_status.as_ref()
        {
            status.mount(base, dialog_viewport, theme, &mut self.font)
        } else if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::ResourceSearch
            && self.resource_ui.has_dialog()
        {
            self.resource_ui
                .mount_dialog(base, width as f32, height as f32, theme, &mut self.font)
        } else {
            base
        }
    }
    fn pushed_page(&mut self, size: Size, theme: &Theme, reduce_motion: bool) -> Option<View> {
        if self.pc_files.is_some() {
            let (width, height) = (size.width, size.height);
            if let Some(ui) = self.pc_files.as_mut() {
                let view = ui.view(width, height, theme, &mut self.font, reduce_motion);
                return Some(ui.mount_overlays(view, width, height, theme, &mut self.font));
            }
        }
        if self.runtime_visible() {
            let host = self.runtime_ui.view_page(size.width, size.height, theme, &mut self.font, reduce_motion);
            return Some(self.runtime_ui.mount_dialog(host, size.width, size.height, theme, &mut self.font));
        }
        if self.state.section == Section::Settings
            && (self.settings_route == SettingsRoute::PcEngine
                || (self.settings_route == SettingsRoute::Root && self.settings_ui.preview_visible()))
        {
            let (width, height) = (size.width, size.height);
            let view = if self.settings_route == SettingsRoute::PcEngine {
                self.settings_ui.view_pc_page(
                    width,
                    height,
                    theme,
                    &mut self.font,
                    &self.state.settings,
                    reduce_motion,
                )
            } else {
                self.settings_ui.view_page(
                    width,
                    height,
                    theme,
                    &mut self.font,
                    &self.state.settings,
                    reduce_motion,
                )
            };
            let view = self.settings_ui.mount_overlay(
                view,
                width,
                height,
                theme,
                &mut self.font,
                reduce_motion,
            );
            return Some(
                self.settings_ui
                    .mount_dialog(view, width, height, theme, &mut self.font),
            );
        }
        if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::ResourceSearch
        {
            let (width, height) = (size.width, size.height);
            let view = self.resource_ui.view_page(
                width,
                height,
                theme,
                &mut self.font,
                &self.state.resource_settings,
                reduce_motion,
            );
            return Some(
                self.resource_ui
                    .mount_dialog(view, width, height, theme, &mut self.font),
            );
        }
        if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::VirtualControls
        {
            let (width, height) = (size.width, size.height);
            if let Some(ui) = self.virtual_controls.as_mut() {
                let view = ui.view(width, height, theme, &mut self.font, reduce_motion);
                return Some(ui.mount_overlays(
                    view,
                    width,
                    height,
                    theme,
                    &mut self.font,
                    reduce_motion,
                ));
            }
            return Some(View::group("virtual-controls.missing", []));
        }
        if self.compatibility_lab.is_some()
            || ((self.downloads.is_some() || self.browser.is_some()) && self.scrape_select.is_none())
        {
            let (width, height) = (size.width, size.height);
            let base = if let Some(lab) = self.compatibility_lab.as_mut() {
                let view = lab.view(
                    &self.state,
                    width,
                    height,
                    theme,
                    &mut self.font,
                    reduce_motion,
                );
                lab.mount_overlay(view, width, height, theme, &mut self.font, reduce_motion)
            } else if let Some(browser) = self.browser.as_mut() {
                browser.view(width, height, theme, &mut self.font)
            } else {
                self.downloads.as_mut().expect("downloads route").view(
                    width,
                    height,
                    theme,
                    &mut self.font,
                )
            };
            if let Some(picker) = self.game_source_picker.as_mut() {
                picker.system_insets = Default::default();
                return Some(picker.view(base, width, height, theme, &mut self.font));
            }
            if self.home.has_dialog() {
                return Some(self.home.mount_overlays(
                    base,
                    width,
                    height,
                    theme,
                    &mut self.font,
                    &self.state,
                ));
            }
            return Some(base);
        }
        if let Some(ai) = self.ai_workbench.as_mut() {
            return Some(ai.view(
                size.width,
                size.height,
                theme,
                &mut self.font,
                reduce_motion,
            ));
        }
        if let Some(scrape) = self.scrape_select.as_mut() {
            return Some(scrape.view(size.width, size.height, theme, &mut self.font, self.scale));
        }
        if let Some(history) = self.package_history.as_ref() {
            return Some(history.view(size.width, size.height, theme, &mut self.font));
        }
        if let Some(official_games) = self.official_games.as_mut() {
            let view = official_games.view(
                size.width,
                size.height,
                theme,
                &mut self.font,
                reduce_motion,
            );
            return Some(official_games.mount_overlay(
                view,
                size.width,
                size.height,
                theme,
                &mut self.font,
                reduce_motion,
            ));
        }
        if self.resource_detail.is_some() {
            let view = self
                .resource_detail
                .as_mut()
                .expect("detail presence checked")
                .view_page(size.width, size.height, theme, &mut self.font, self.scale);
            return Some(view);
        }
        None
    }
}

fn safe_content(mut child: View, area: rustui::render::Rect, width: f64, height: f64) -> View {
    if area.x0 == 0.0 && area.y0 == 0.0 && area.x1 == width && area.y1 == height {
        return child;
    }
    child.layout.absolute = Some(rustui::core::AbsolutePosition {
        left: area.x0 as f32,
        top: area.y0 as f32,
    });
    child.layout.width = Some(area.width() as f32);
    child.layout.height = Some(area.height() as f32);
    View::new(
        "launcher-safe-content",
        Widget::Surface {
            color: ColorRole::Surface,
            radius: 0.0,
        },
    )
    .with_layout(rustui::core::Layout {
        width: Some(width as f32),
        height: Some(height as f32),
        ..Default::default()
    })
    .with_children([child])
}
