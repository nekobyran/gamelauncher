//! Settings page composition for the active FlutterDesign contract.
//!
//! The source of the layout and interaction contract is the local active
//! FlutterDesign checkout's `app_settings_page.dart` and
//! `app_settings_control_row.dart`. Its LICENSE reserves all rights. This is
//! an independent composition using Must You's existing Rust components.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use ui_core::{
    AbsolutePosition, ColorRole, Command, Direction, KeyInput, Layout, MaterialIcon, Size,
    TextFormat, UiError, UiTree, View, Widget, model::HitTargetStyle,
};

use super::{AppHeaderEnvironment, AppPageHeader, SETTINGS_ACTION_BREAKPOINT_DP};
use crate::consistent_size::AppConsistentSize;
use crate::layouts::{
    AppAdaptiveMasterDetailController, AppCategory, AppCategoryBar, AppCategoryBarViewOptions,
    AppMasterDetailSurfaces,
};
use crate::motion::AppLocalPageSwitcher;

/// Section surface shared by the desktop master-detail and tabbed settings.
pub fn desktop_settings_section(
    metrics: AppConsistentSize,
    key: &str,
    title: &str,
    contents: impl IntoIterator<Item = View>,
) -> View {
    desktop_settings_section_with_backdrop(metrics, false, key, title, contents)
}

/// Only a live acrylic backdrop should be visible through a desktop card.
pub fn desktop_settings_section_with_backdrop(
    metrics: AppConsistentSize,
    acrylic_visible: bool,
    key: &str,
    title: &str,
    contents: impl IntoIterator<Item = View>,
) -> View {
    desktop_section(metrics, acrylic_visible, key, title, contents, true)
}

fn desktop_section(
    metrics: AppConsistentSize,
    acrylic_visible: bool,
    key: &str,
    title: &str,
    contents: impl IntoIterator<Item = View>,
    use_card: bool,
) -> View {
    let heading = View::new(
        format!("{key}.heading"),
        Widget::Text {
            text: title.into(),
            size: metrics.logical(14.0),
            color: ColorRole::OnSurface,
            heading: true,
        },
    )
    .with_text_format(TextFormat {
        weight: 600.0,
        line_height: Some(20.0 / 14.0),
        platform_even_leading: true,
        ..Default::default()
    });
    let rows = section_rows(metrics, key, contents);
    let body = if use_card {
        let radius = metrics.logical(AppSettingsSectionCard::DESKTOP_RADIUS);
        View::new(
            format!("{key}.body"),
            Widget::Surface {
                color: ColorRole::SurfaceContainerHigh,
                radius,
            },
        )
        .with_surface_alpha(if acrylic_visible {
            AppSettingsSectionCard::TRANSLUCENT_ALPHA
        } else {
            1.0
        })
        .with_physical_shadow(ui_core::PhysicalShadow {
            elevation: 0.0,
            color: ColorRole::Shadow,
            alpha: 1.0,
            transparent_occluder: acrylic_visible,
        })
        .with_clip_radii(ui_core::CornerRadii {
            top_left: radius,
            top_right: radius,
            bottom_left: radius,
            bottom_right: radius,
        })
        .with_children(rows)
    } else {
        View::group(format!("{key}.body"), rows)
    };
    let children = if title.is_empty() {
        vec![body]
    } else {
        vec![heading, body]
    };
    View::group(key, children).with_layout(Layout {
        gap: metrics.logical(8.0),
        ..Default::default()
    })
}

// FlutterDesign inserts exactly one separator between neighboring rows.
// Explicit Divider children also act as separators, never as additional rows.
fn section_rows(
    metrics: AppConsistentSize,
    key: &str,
    contents: impl IntoIterator<Item = View>,
) -> Vec<View> {
    let mut rows = Vec::new();
    for (index, child) in contents.into_iter().enumerate() {
        // The upstream card normalizes consecutive separators and removes
        // the final one. Only a pair of actual rows needs a divider.
        if matches!(child.widget, Widget::Divider) {
            continue;
        }
        if !rows.is_empty() {
            rows.push(desktop_settings_divider(
                metrics,
                format!("{key}.divider.{index}"),
            ));
        }
        rows.push(child);
    }
    rows
}

/// FlutterDesign AppTheme.dividerTheme uses 70% of outlineVariant.
pub fn desktop_settings_divider(metrics: AppConsistentSize, key: String) -> View {
    View::new(key, Widget::Divider)
        .with_surface_alpha(0.7)
        .with_layout(Layout {
            height: Some(metrics.logical(1.0)),
            ..Default::default()
        })
        .with_semantics_excluded()
}

#[derive(Clone)]
pub struct AppSettingsSection {
    pub title: String,
    pub children: Vec<View>,
    pub show_title: bool,
}

impl AppSettingsSection {
    pub fn new(title: impl Into<String>, children: impl IntoIterator<Item = View>) -> Self {
        Self {
            title: title.into(),
            children: children.into_iter().collect(),
            show_title: true,
        }
    }

    /// Build a section with platform defaults outside an AppSettingsPage.
    pub fn view(self, key: &str) -> View {
        let desktop = !cfg!(any(target_os = "android", target_os = "ios"));
        self.view_with_environment(key, desktop, false, AppConsistentSize::default(), false)
    }

    pub fn view_with_environment(
        self,
        section_key: &str,
        desktop: bool,
        rtl: bool,
        metrics: AppConsistentSize,
        _acrylic_visible: bool,
    ) -> View {
        let title = if self.show_title {
            self.title
        } else {
            String::new()
        };
        // GameLauncher uses FlutterDesign's unboxed AppSettingsSection.
        // Keep card decoration exclusive to explicit AppSettingsSectionCard.
        let mut children = Vec::new();
        if !title.is_empty() {
            let title = View::new(
                format!("{section_key}.title"),
                Widget::Text {
                    text: title,
                    size: metrics.logical(if desktop { 13.0 } else { 14.0 }),
                    color: ColorRole::Primary,
                    heading: true,
                },
            )
            .with_text_format(TextFormat {
                weight: if desktop { 600.0 } else { 700.0 },
                line_height: Some(if desktop { 18.0 / 13.0 } else { 20.0 / 14.0 }),
                letter_spacing: if desktop { 0.0 } else { 0.1 },
                platform_even_leading: true,
                rtl: Some(rtl),
                ..TextFormat::default()
            });
            let edge = |side| spacer(&format!("{section_key}.title-{side}"), Some(8.0), None);
            children.push(
                View::group(
                    format!("{section_key}.title-row"),
                    [edge("start"), title, edge("end")],
                )
                .with_layout(Layout {
                    direction: Direction::Row,
                    rtl,
                    gap: 0.0,
                    ..Layout::default()
                }),
            );
            children.push(spacer(
                &format!("{section_key}.heading-gap"),
                None,
                Some(8.0),
            ));
        }
        children.push(
            View::group(format!("{section_key}.body"), self.children).with_layout(Layout {
                rtl,
                gap: if desktop { metrics.logical(8.0) } else { 0.0 },
                stretch_children: true,
                ..Layout::default()
            }),
        );
        if !desktop {
            children.push(spacer(&format!("{section_key}.bottom"), None, Some(24.0)));
        }
        View::group(section_key, children).with_layout(Layout {
            rtl,
            gap: 0.0,
            stretch_children: true,
            ..Layout::default()
        })
    }
}

/// Titled settings rows with a desktop or touch surface. A compact pane
/// may supply its own surface by setting `use_card` to false.
#[derive(Clone)]
pub struct AppSettingsSectionCard {
    pub title: String,
    pub children: Vec<View>,
    pub use_card: bool,
}

impl AppSettingsSectionCard {
    pub const DESKTOP_RADIUS: f32 = 12.0;
    pub const TOUCH_RADIUS: f32 = 20.0;
    pub const TRANSLUCENT_ALPHA: f32 = 0.72;

    pub fn new(title: impl Into<String>, children: impl IntoIterator<Item = View>) -> Self {
        Self {
            title: title.into(),
            children: children.into_iter().collect(),
            use_card: true,
        }
    }

    pub fn use_card(mut self, enabled: bool) -> Self {
        self.use_card = enabled;
        self
    }

    pub fn view(self, key: &str) -> View {
        let desktop = !cfg!(any(target_os = "android", target_os = "ios"));
        self.view_with_environment(key, desktop, false, AppConsistentSize::default(), false)
    }

    pub fn view_with_environment(
        self,
        section_key: &str,
        desktop: bool,
        rtl: bool,
        metrics: AppConsistentSize,
        acrylic_visible: bool,
    ) -> View {
        let title = self.title.as_str();
        if desktop {
            let mut view = desktop_section(
                metrics,
                acrylic_visible,
                section_key,
                title,
                self.children,
                self.use_card,
            );
            view.layout.rtl = rtl;
            return view;
        }
        let mut children = Vec::new();
        if !title.is_empty() {
            let title = View::new(
                format!("{section_key}.title"),
                Widget::Text {
                    text: title.to_owned(),
                    size: 14.0,
                    color: ColorRole::Primary,
                    heading: true,
                },
            )
            .with_text_format(TextFormat {
                weight: 700.0,
                line_height: Some(20.0 / 14.0),
                letter_spacing: 0.1,
                platform_even_leading: true,
                rtl: Some(rtl),
                ..TextFormat::default()
            });
            children.push(
                View::group(
                    format!("{section_key}.title-row"),
                    [
                        spacer(&format!("{section_key}.title-start"), Some(8.0), None),
                        title,
                        spacer(&format!("{section_key}.title-end"), Some(8.0), None),
                    ],
                )
                .with_layout(Layout {
                    direction: Direction::Row,
                    rtl,
                    ..Layout::default()
                }),
            );
        }
        let body_key = format!("{section_key}.body");
        let rows = section_rows(metrics, section_key, self.children);
        let content = if self.use_card {
            let radius = Self::TOUCH_RADIUS;
            View::new(
                body_key,
                Widget::Surface {
                    color: ColorRole::SurfaceContainerLow,
                    radius,
                },
            )
            .with_surface_alpha(Self::TRANSLUCENT_ALPHA)
            .with_clip_radii(ui_core::CornerRadii {
                top_left: radius,
                top_right: radius,
                bottom_left: radius,
                bottom_right: radius,
            })
            .with_children(rows)
        } else {
            View::group(body_key, rows)
        }
        .with_layout(Layout {
            rtl,
            ..Layout::default()
        });
        children.push(content);
        // The mobile card owns its bottom inset, including the last card.
        // The column already contributes an 8 dp gap above this spacer.
        children.push(spacer(&format!("{section_key}.bottom"), None, Some(16.0)));
        View::group(section_key, children).with_layout(Layout {
            gap: 8.0,
            rtl,
            ..Layout::default()
        })
    }
}

/// A read-only settings row with an optional leading icon and trailing value.
/// Renderers and generated applications share the same spacing and type scale.
pub fn settings_info_row(
    metrics: AppConsistentSize,
    key: &str,
    title: &str,
    subtitle: Option<&str>,
    trailing: Option<&str>,
    icon: Option<MaterialIcon>,
) -> View {
    info_row(metrics, key, title, subtitle, trailing, icon, None)
}

/// A fixed trailing slot matching a SizedBox around a right-aligned
/// FittedBox. Keep the complete text available to accessibility clients.
pub fn settings_info_row_fitted(
    metrics: AppConsistentSize,
    key: &str,
    title: &str,
    subtitle: Option<&str>,
    trailing: &str,
    icon: Option<MaterialIcon>,
    width: f32,
) -> View {
    info_row(
        metrics,
        key,
        title,
        subtitle,
        Some(trailing),
        icon,
        Some(width),
    )
}

fn info_row(
    metrics: AppConsistentSize,
    key: &str,
    title: &str,
    subtitle: Option<&str>,
    trailing: Option<&str>,
    icon: Option<MaterialIcon>,
    fitted_width: Option<f32>,
) -> View {
    let prefix = key;
    let mut labels = vec![
        View::text(format!("{prefix}.title"), title, metrics.logical(14.0)).with_text_format(
            TextFormat {
                line_height: Some(20.0 / 14.0),
                platform_even_leading: true,
                ..Default::default()
            },
        ),
    ];
    if let Some(subtitle) = subtitle {
        labels.push(
            View::new(
                format!("{prefix}.subtitle"),
                Widget::Text {
                    text: subtitle.into(),
                    size: metrics.logical(12.0),
                    color: ColorRole::OnSurfaceVariant,
                    heading: false,
                },
            )
            .with_text_format(TextFormat {
                line_height: Some(18.0 / 12.0),
                platform_even_leading: true,
                ..Default::default()
            }),
        );
    }
    // Match ListTileTheme's horizontal inset without adding 16 dp above and
    // below both text lines. Larger text can still increase the row height.
    let vertical = if subtitle.is_some() { 15.0 } else { 4.0 };
    let space = |suffix: &str, width: f32| {
        spacer(
            &format!("{prefix}.{suffix}"),
            Some(metrics.logical(width)),
            None,
        )
    };
    let mut children = vec![space("start", 16.0 - vertical)];
    if let Some(icon) = icon {
        children.push(
            View::new(
                format!("{prefix}.icon"),
                Widget::Icon {
                    icon,
                    size: metrics.logical(24.0),
                    color: ColorRole::OnSurfaceVariant,
                },
            )
            .with_semantics_excluded(),
        );
        children.push(space("icon-gap", 10.0));
    }
    children.push(
        View::group(format!("{prefix}.labels"), labels).with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        }),
    );
    if let Some(trailing) = trailing {
        children.push(space("value-gap", 10.0));
        let value = View::new(
            format!("{prefix}.value"),
            Widget::Text {
                text: trailing.into(),
                size: metrics.logical(12.0),
                color: ColorRole::OnSurfaceVariant,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            weight: 500.0,
            line_height: Some(16.0 / 12.0),
            platform_even_leading: true,
            overflow: if fitted_width.is_some() {
                ui_core::TextOverflow::ScaleDownRight
            } else {
                ui_core::TextOverflow::Wrap
            },
            ..Default::default()
        });
        children.push(match fitted_width {
            Some(width) => value.with_layout(Layout {
                width: Some(metrics.logical(width)),
                ..Layout::default()
            }),
            None => value,
        });
    }
    children.push(space("end", 16.0 - vertical));
    View::group(prefix, children).with_layout(Layout {
        direction: Direction::Row,
        min_height: metrics.logical(if subtitle.is_some() { 68.0 } else { 52.0 }),
        padding: metrics.logical(vertical),
        ..Layout::default()
    })
}

#[derive(Clone)]
pub struct AppSettingsCategory {
    pub label: String,
    pub sections: Vec<AppSettingsSection>,
}

/// A stable identity independent of the category's label and position.
#[derive(Clone)]
pub struct AppSettingsKeyedCategory {
    pub key: String,
    pub category: AppSettingsCategory,
}

impl AppSettingsKeyedCategory {
    pub fn new(key: impl Into<String>, category: AppSettingsCategory) -> Self {
        Self {
            key: key.into(),
            category,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppSettingsEvent {
    SelectCategory(usize),
    Save,
    RequestRestoreConfirmation,
    RestoreDefaults,
}

/// Measurements belong to the current window and its actual text scale.
/// Measure labels using `AppCategoryBar::label_size` and `label_format`.
/// `content_size` is the space below the header and category bar, and
/// `actions_width` is the measured width of the two actions including their inner gap.
/// All category children must have distinct keys across the page, including
/// inactive ones.
#[derive(Clone)]
pub struct AppSettingsPageViewOptions<'a> {
    pub header: AppHeaderEnvironment,
    pub content_size: Size,
    pub label_widths: &'a [f64],
    pub max_label_height: f64,
    pub actions_width: Option<f64>,
    pub reduce_motion: bool,
    /// Alpha in 0..=1 of the window background for the header and category bar.
    /// `None` keeps their ordinary themed surface.
    pub window_fill_opacity: Option<f32>,
    /// Optional host-rendered save and restore controls, in that order. Their
    /// root keys are assigned by the page and their enabled state is controlled
    /// by the page flags. This permits platform icon assets without changing
    /// the semantics or the command keys.
    pub actions: Option<[View; 2]>,
}

impl<'a> AppSettingsPageViewOptions<'a> {
    pub fn new(content_size: Size, label_widths: &'a [f64]) -> Self {
        Self {
            header: AppHeaderEnvironment::default(),
            content_size,
            label_widths,
            max_label_height: 20.0,
            actions_width: None,
            reduce_motion: false,
            window_fill_opacity: None,
            actions: None,
        }
    }
}

/// Category-tab settings page. The host owns the setting values, save action,
/// confirmation dialog, frame clock, text measurement and window backdrop.
pub struct AppSettingsPage {
    pub title: String,
    pub subtitle: Option<String>,
    /// Update values and labels in place. Use `set_categories` for keyed
    /// insertions, removals or reordering.
    pub categories: Vec<AppSettingsCategory>,
    pub save_enabled: bool,
    pub restore_defaults_enabled: bool,
    key: String,
    category_keys: Vec<String>,
    legacy_keys: bool,
    selection: usize,
    confirming: bool,
    reduce_motion: bool,
    bar: AppCategoryBar,
    switcher: AppLocalPageSwitcher,
    category_focus: HashMap<String, String>,
}

impl AppSettingsPage {
    pub const SAVE_KEY: &'static str = "app-settings-save";
    pub const RESTORE_KEY: &'static str = "app-settings-restore-defaults";
    pub const RESTORE_TITLE: &'static str = "恢复默认设置？";
    pub const RESTORE_EXPLANATION: &'static str = "此操作会重置全部设置，且不会自动保存。";

    /// Compatibility constructor. Index-based identities are stable only
    /// while categories stay in the same order.
    pub fn new(categories: Vec<AppSettingsCategory>, initial_index: usize) -> Self {
        let categories = categories
            .into_iter()
            .enumerate()
            .map(|(index, category)| AppSettingsKeyedCategory::new(index.to_string(), category))
            .collect();
        let mut page = Self::new_keyed("app-settings", categories, initial_index);
        page.legacy_keys = true;
        page
    }

    /// Category keys must be unique. Use the same page key for every rebuild.
    pub fn new_keyed(
        key: impl Into<String>,
        categories: Vec<AppSettingsKeyedCategory>,
        initial_index: usize,
    ) -> Self {
        Self::assert_categories(&categories, initial_index);
        let key = key.into();
        let (category_keys, categories): (Vec<_>, Vec<_>) = categories
            .into_iter()
            .map(|entry| (entry.key, entry.category))
            .unzip();
        let bar = AppCategoryBar::new(
            format!("{key}-categories"),
            Self::bar_categories(&category_keys, &categories),
            initial_index,
        );
        let switcher = AppLocalPageSwitcher::new(Some(category_keys[initial_index].clone()), false);
        Self {
            title: "设置".to_owned(),
            subtitle: None,
            categories,
            save_enabled: true,
            restore_defaults_enabled: true,
            key,
            category_keys,
            legacy_keys: false,
            selection: initial_index,
            confirming: false,
            reduce_motion: false,
            bar,
            switcher,
            category_focus: HashMap::new(),
        }
    }

    fn assert_categories(categories: &[AppSettingsKeyedCategory], selected: usize) {
        assert!(!categories.is_empty() && selected < categories.len());
        let mut keys = HashSet::new();
        assert!(
            categories.iter().all(|entry| keys.insert(&entry.key)),
            "duplicate settings category key"
        );
    }

    fn bar_categories(keys: &[String], categories: &[AppSettingsCategory]) -> Vec<AppCategory> {
        keys.iter()
            .zip(categories)
            .map(|(key, category)| AppCategory {
                key: key.clone(),
                label: category.label.clone(),
            })
            .collect()
    }

    /// Select the reference category transition before the first frame.
    pub fn use_flutter_design_content(&mut self) {
        self.switcher = AppLocalPageSwitcher::flutter_design(
            Some(self.category_keys[self.selected()].clone()),
            self.reduce_motion,
        );
    }

    /// Replace and reorder categories while retaining selection by key. If the
    /// selected category was removed, the previous index is clamped.
    pub fn set_categories(&mut self, categories: Vec<AppSettingsKeyedCategory>) {
        let old_key = self.category_keys[self.selected()].clone();
        let index = categories
            .iter()
            .position(|entry| entry.key == old_key)
            .unwrap_or_else(|| self.selection.min(categories.len().saturating_sub(1)));
        Self::assert_categories(&categories, index);
        let (keys, values): (Vec<_>, Vec<_>) = categories
            .into_iter()
            .map(|entry| (entry.key, entry.category))
            .unzip();
        self.categories = values;
        if !self.legacy_keys && self.category_keys == keys {
            // A host can rebuild its controlled values during an active transition.
            self.sync_categories();
            return;
        }
        self.category_keys = keys;
        let keys = &self.category_keys;
        self.category_focus.retain(|key, _| keys.contains(key));
        self.legacy_keys = false;
        self.selection = index;
        self.bar = AppCategoryBar::new(
            format!("{}-categories", self.key),
            Self::bar_categories(&self.category_keys, &self.categories),
            index,
        );
        self.switcher
            .select(self.category_keys[index].clone(), true);
    }

    fn sync_categories(&mut self) {
        assert!(
            !self.categories.is_empty(),
            "settings categories must not be empty"
        );
        if self.category_keys.len() != self.categories.len() {
            assert!(
                self.legacy_keys,
                "use set_categories to replace keyed settings categories"
            );
            self.category_keys = (0..self.categories.len())
                .map(|index| index.to_string())
                .collect();
            self.selection = self.selection.min(self.categories.len() - 1);
            self.bar = AppCategoryBar::new(
                format!("{}-categories", self.key),
                Self::bar_categories(&self.category_keys, &self.categories),
                self.selection,
            );
            self.switcher
                .select(self.category_keys[self.selection].clone(), true);
        } else {
            for (tab, category) in self.bar.categories.iter_mut().zip(&self.categories) {
                tab.label.clone_from(&category.label);
            }
        }
    }

    pub fn selected(&self) -> usize {
        self.selection.min(self.categories.len() - 1)
    }
    pub fn selected_key(&self) -> &str {
        &self.category_keys[self.selected()]
    }
    /// Useful for deferring expensive child construction until the category is visible.
    pub fn is_category_visible(&self, index: usize) -> bool {
        self.category_keys.get(index).is_some_and(|key| {
            self.switcher.current() == Some(key.as_str())
                || self.switcher.outgoing() == Some(key.as_str())
        })
    }

    pub fn save_key(&self) -> String {
        format!("{}-save", self.key)
    }
    pub fn restore_key(&self) -> String {
        format!("{}-restore-defaults", self.key)
    }
    pub fn header_back_key(&self) -> String {
        format!("{}-header.back", self.key)
    }

    pub fn category_tab_key(&self, index: usize) -> String {
        if self.legacy_keys {
            format!("{}-category-{index}", self.key)
        } else {
            self.bar.tab_key(index)
        }
    }

    pub fn category_scroll_key(&self, index: usize) -> String {
        if self.legacy_keys {
            format!("{}-category-content-{index}", self.key)
        } else {
            let category = &self.category_keys[index];
            format!(
                "{}-category-content-{}:{}",
                self.key,
                category.len(),
                category
            )
        }
    }

    /// Apply the host's controlled selection. Returns false for an invalid
    /// index or a repeated selection, which never restarts the transition.
    pub fn set_selected(&mut self, index: usize, reduce_motion: bool) -> bool {
        self.sync_categories();
        self.reduce_motion = reduce_motion;
        self.switcher.set_reduce_motion(reduce_motion);
        if index >= self.categories.len() || index == self.selection {
            return false;
        }
        self.selection = index;
        self.bar.set_selected(index, reduce_motion);
        self.switcher
            .select(self.category_keys[index].clone(), reduce_motion);
        true
    }

    pub fn set_selected_key(&mut self, key: &str, reduce_motion: bool) -> bool {
        self.sync_categories();
        let Some(index) = self
            .category_keys
            .iter()
            .position(|candidate| candidate == key)
        else {
            return false;
        };
        self.set_selected(index, reduce_motion)
    }

    /// Only call while a category tab owns keyboard focus. The caller can
    /// apply the returned index with `set_selected` and focus `category_tab_key`.
    pub fn category_key_navigation(&self, key: KeyInput, rtl: bool) -> Option<usize> {
        self.bar.key_navigation(key, rtl)
    }

    /// Observe the currently focused setting before a category or route
    /// change. Call after input while this page is mounted.
    pub fn remember_focus(&mut self, tree: &UiTree) {
        let snapshot = tree.snapshot(0);
        let Some(focused) = snapshot.nodes.iter().find(|node| node.focused) else {
            return;
        };
        let scroll_key = self.category_scroll_key(self.selected());
        let mut current = Some(focused.id);
        while let Some(id) = current {
            let Some(node) = snapshot.nodes.iter().find(|node| node.id == id) else {
                break;
            };
            if node.key == scroll_key {
                let category = self.selected_key().to_owned();
                self.category_focus.insert(category, focused.key.clone());
                return;
            }
            current = node.parent;
        }
    }

    /// Restore the last setting focus after the selected view has been
    /// reconciled and laid out. A removed or disabled control returns UiError.
    pub fn restore_category_focus(&self, tree: &mut UiTree) -> Result<bool, UiError> {
        let Some(key) = self.category_focus.get(self.selected_key()) else {
            return Ok(false);
        };
        tree.focus(key)?;
        Ok(true)
    }

    /// The host may forward horizontal strip scrolling, dragging and wheel
    /// input to this shared controller. Apply any returned selection through
    /// this page rather than mutating the controller's `selected_index`.
    pub fn category_bar_mut(&mut self) -> &mut AppCategoryBar {
        &mut self.bar
    }

    /// Controlled dispatch does not change the selected category. Restore
    /// requests must be resolved with `confirm_restore` after the host dialog.
    pub fn handle_controlled(&mut self, action: &Command) -> Option<AppSettingsEvent> {
        self.sync_categories();
        if self.confirming {
            return None;
        }
        let Command::Click { key } = action else {
            return None;
        };
        if *key == self.save_key() && self.save_enabled {
            return Some(AppSettingsEvent::Save);
        }
        if *key == self.restore_key() && self.restore_defaults_enabled {
            self.confirming = true;
            return Some(AppSettingsEvent::RequestRestoreConfirmation);
        }
        (0..self.categories.len())
            .find(|index| *index != self.selected() && *key == self.category_tab_key(*index))
            .map(AppSettingsEvent::SelectCategory)
    }

    /// Compatibility dispatch updates selection immediately.
    pub fn handle(&mut self, action: &Command) -> Option<AppSettingsEvent> {
        let event = self.handle_controlled(action)?;
        if let AppSettingsEvent::SelectCategory(index) = event {
            self.set_selected(index, self.reduce_motion);
        }
        Some(event)
    }

    pub fn confirm_restore(&mut self, confirm: bool) -> Option<AppSettingsEvent> {
        (std::mem::take(&mut self.confirming) && confirm && self.restore_defaults_enabled)
            .then_some(AppSettingsEvent::RestoreDefaults)
    }

    /// Advance both the category indicator and local page fade once per frame.
    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) -> bool {
        self.reduce_motion = reduce_motion;
        self.switcher.set_reduce_motion(reduce_motion);
        if self.bar.needs_animation() {
            self.bar.advance(elapsed, reduce_motion);
        }
        self.switcher.advance(elapsed);
        self.bar.needs_animation() || self.switcher.is_animating()
    }

    const ACTION_LEADING_GAP: f32 = 12.0;

    /// Width of the Flutter settings actions, including the spacer before Save.
    pub fn action_group_width(width: f32, desktop: bool, measured: Option<f64>) -> f64 {
        let controls = measured.unwrap_or_else(|| {
            if width >= SETTINGS_ACTION_BREAKPOINT_DP {
                if desktop { 76.0 + 8.0 + 98.0 } else { 200.0 }
            } else if desktop {
                64.0
            } else {
                96.0
            }
        });
        controls + f64::from(Self::ACTION_LEADING_GAP)
    }

    fn actions(
        &self,
        width: f32,
        desktop: bool,
        rtl: bool,
        overrides: Option<[View; 2]>,
    ) -> Vec<View> {
        let labeled = width >= SETTINGS_ACTION_BREAKPOINT_DP;
        let height = if desktop { 32.0 } else { 48.0 };
        let defaults = || {
            if labeled {
                [
                    labeled_action(
                        &self.save_key(),
                        "保存",
                        MaterialIcon::SaveOutlined,
                        true,
                        desktop,
                        rtl,
                    ),
                    labeled_action(
                        &self.restore_key(),
                        "恢复默认",
                        MaterialIcon::RestartAltRounded,
                        false,
                        desktop,
                        rtl,
                    ),
                ]
            } else {
                [
                    compact_action(&self.save_key(), "保存", MaterialIcon::SaveOutlined, height),
                    compact_action(
                        &self.restore_key(),
                        "恢复默认",
                        MaterialIcon::RestartAltRounded,
                        height,
                    ),
                ]
            }
        };
        let overridden = overrides.is_some();
        let [mut save, mut restore] = overrides.unwrap_or_else(defaults);
        if overridden {
            save.key = self.save_key();
            restore.key = self.restore_key();
        }
        save.disabled |= !self.save_enabled;
        restore.disabled |= !self.restore_defaults_enabled;
        let mut actions = vec![
            spacer(
                &format!("{}.action-start", self.key),
                Some(Self::ACTION_LEADING_GAP),
                None,
            ),
            save,
        ];
        if labeled {
            actions.push(spacer(&format!("{}.action-gap", self.key), Some(8.0), None));
        }
        actions.push(restore);
        actions
    }

    fn rename_legacy_tabs(&self, view: &mut View) {
        if !self.legacy_keys {
            return;
        }
        for index in 0..self.categories.len() {
            let original = format!("{}-categories:category:{index}", self.key);
            rename_view_key(view, &original, &self.category_tab_key(index));
        }
    }

    fn header(&self, environment: AppHeaderEnvironment, alpha: Option<f32>) -> View {
        let header = AppPageHeader {
            subtitle: self.subtitle.clone(),
            ..AppPageHeader::new(&self.title)
        };
        let mut view = header.view_with_options(&format!("{}-header", self.key), environment);
        if let Some(alpha) = alpha {
            if matches!(&view.widget, Widget::Surface { .. }) {
                view = view.with_surface_alpha(alpha);
            }
        }
        view
    }

    const CATEGORY_VERTICAL_INSET: f32 = 8.0;

    pub fn category_bar_height(desktop: bool, max_label_height: f64) -> f32 {
        AppCategoryBar::bar_height(desktop, max_label_height) as f32
            + 2.0 * Self::CATEGORY_VERTICAL_INSET
    }

    fn category_insets(desktop: bool) -> (f32, f32) {
        if desktop { (20.0, 12.0) } else { (8.0, 0.0) }
    }

    fn padded_categories(&self, bar: View, desktop: bool, rtl: bool) -> View {
        let (start, end) = Self::category_insets(desktop);
        let row = View::group(
            format!("{}.category-row", self.key),
            [
                spacer(&format!("{}.category-start", self.key), Some(start), None),
                bar,
                spacer(&format!("{}.category-end", self.key), Some(end), None),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            rtl,
            ..Layout::default()
        });
        View::group(
            format!("{}.category-padding", self.key),
            [
                spacer(
                    &format!("{}.category-top", self.key),
                    None,
                    Some(Self::CATEGORY_VERTICAL_INSET),
                ),
                row,
                spacer(
                    &format!("{}.category-bottom", self.key),
                    None,
                    Some(Self::CATEGORY_VERTICAL_INSET),
                ),
            ],
        )
    }

    /// Only the incoming and fading-out categories participate in layout.
    /// The page retains scroll offsets by key. The host owns edited values.
    pub fn view_measured(&mut self, options: &AppSettingsPageViewOptions<'_>) -> View {
        self.view_measured_with_metrics(options, AppConsistentSize::default())
    }

    pub fn view_measured_with_metrics(
        &mut self,
        options: &AppSettingsPageViewOptions<'_>,
        metrics: AppConsistentSize,
    ) -> View {
        self.view_measured_with_logical_width(
            options,
            metrics,
            f64::from(options.content_size.width),
        )
    }

    /// Preserve the host's logical width until after centering. Converting a
    /// fractional viewport to f32 first shifts rounded card edges at high DPI.
    pub fn view_measured_with_logical_width(
        &mut self,
        options: &AppSettingsPageViewOptions<'_>,
        metrics: AppConsistentSize,
        logical_width: f64,
    ) -> View {
        self.sync_categories();
        self.reduce_motion = options.reduce_motion;
        self.switcher.set_reduce_motion(options.reduce_motion);
        let desktop = options.header.desktop;
        let width = options.content_size.width;
        let action_width = Self::action_group_width(width, desktop, options.actions_width);
        let actions = self.actions(width, desktop, options.header.rtl, options.actions.clone());
        let (start, end) = Self::category_insets(desktop);
        let mut bar = self.bar.view_scrolling(
            &AppCategoryBarViewOptions {
                width: f64::from((width - start - end).max(0.0)),
                label_widths: options.label_widths,
                max_label_height: options.max_label_height,
                desktop,
                rtl: options.header.rtl,
                actions_width: action_width,
                transparent_window: false,
            },
            actions,
        );
        if let Some(alpha) = options.window_fill_opacity {
            bar = bar.with_surface_alpha(alpha);
        }
        self.rename_legacy_tabs(&mut bar);
        let bar = self.padded_categories(bar, desktop, options.header.rtl);
        let content = self.category_stack(
            options.content_size,
            logical_width,
            desktop,
            options.header.rtl,
            metrics,
            options.window_fill_opacity.is_some_and(|alpha| alpha < 1.0),
        );
        View::group(
            self.key.clone(),
            [
                self.header(options.header, options.window_fill_opacity),
                bar,
                content,
            ],
        )
        .with_layout(Layout {
            width: Some(width),
            ..Layout::default()
        })
    }

    /// Existing unmeasured call remains available. Use `view_measured` for
    /// scrolling tabs and transitions. Both views retain category scroll offsets.
    pub fn view(&self, desktop: bool, width: f32, safe_top: f32, can_pop: bool) -> View {
        let selected = self.selected();
        let keys: Vec<String> = (0..self.categories.len())
            .map(|index| {
                self.category_keys
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| index.to_string())
            })
            .collect();
        let bar = AppCategoryBar::new(
            format!("{}-categories", self.key),
            Self::bar_categories(&keys, &self.categories),
            selected,
        );
        let mut tabs = bar.view(
            desktop,
            20.0,
            false,
            self.actions(width, desktop, false, None),
        );
        self.rename_legacy_tabs(&mut tabs);
        let (start, end) = Self::category_insets(desktop);
        tabs.layout.width = Some((width - start - end).max(0.0));
        let tabs = self.padded_categories(tabs, desktop, false);
        let environment = AppHeaderEnvironment {
            desktop,
            safe_top,
            route_can_dismiss: can_pop,
            ..AppHeaderEnvironment::default()
        };
        View::group(
            self.key.clone(),
            [
                self.header(environment, None),
                tabs,
                self.category_view(
                    selected,
                    desktop,
                    false,
                    f64::from(width),
                    AppConsistentSize::default(),
                    false,
                ),
            ],
        )
        .with_retained_scroll_keys(
            (0..self.categories.len()).map(|index| self.category_scroll_key(index)),
        )
    }

    fn category_stack(
        &self,
        size: Size,
        logical_width: f64,
        desktop: bool,
        rtl: bool,
        metrics: AppConsistentSize,
        acrylic_visible: bool,
    ) -> View {
        let mut content = self
            .switcher
            .view(&format!("{}-content", self.key), size, |key| {
                let index = self
                    .category_keys
                    .iter()
                    .position(|k| k == key)
                    .expect("the switcher only contains mounted category keys");
                self.category_view(index, desktop, rtl, logical_width, metrics, acrylic_visible)
            });
        content.layout.grow = 1.0;
        content.with_retained_scroll_keys(
            (0..self.categories.len()).map(|index| self.category_scroll_key(index)),
        )
    }

    fn category_view(
        &self,
        index: usize,
        desktop: bool,
        rtl: bool,
        width: f64,
        metrics: AppConsistentSize,
        acrylic_visible: bool,
    ) -> View {
        let key = self.category_scroll_key(index);
        let sections =
            self.categories[index]
                .sections
                .iter()
                .enumerate()
                .map(|(section_index, section)| {
                    let section_key = format!("{key}.section.{section_index}");
                    section.clone().view_with_environment(
                        &section_key,
                        desktop,
                        rtl,
                        metrics,
                        acrylic_visible,
                    )
                });
        let list = View::group(format!("{key}.sections"), sections).with_layout(Layout {
            gap: if desktop {
                metrics.logical(crate::theme::AppDesktopSettingsList::SECTION_GAP)
            } else {
                0.0
            },
            max_width: desktop
                .then_some(metrics.logical(crate::theme::AppDesktopSettingsList::CONTENT_WIDTH)),
            grow: 1.0,
            rtl,
            ..Layout::default()
        });
        let inset = if desktop { metrics.logical(28.0) } else { 32.0 };
        let trailing = if desktop {
            (width as f32
                - inset
                - metrics.logical(crate::theme::AppDesktopSettingsList::CONTENT_WIDTH))
            .max(inset)
        } else {
            inset
        };
        let edge = |side| {
            View::group(format!("{key}.{side}"), [])
                .with_layout(Layout {
                    width: Some(if side == "start" { inset } else { trailing }),
                    ..Layout::default()
                })
                .with_semantics_excluded()
        };
        let horizontal = View::group(
            format!("{key}.horizontal"),
            [edge("start"), list, edge("end")],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            rtl,
            ..Layout::default()
        });
        let list = View::group(
            format!("{key}.padded"),
            [
                spacer(
                    &format!("{key}.top"),
                    None,
                    Some(if desktop { metrics.logical(24.0) } else { 28.0 }),
                ),
                horizontal,
                spacer(
                    &format!("{key}.bottom"),
                    None,
                    Some(if desktop { metrics.logical(40.0) } else { 48.0 }),
                ),
            ],
        );
        View::new(key, Widget::Scroll)
            .with_layout(Layout {
                grow: 1.0,
                rtl,
                ..Layout::default()
            })
            .with_children([list])
    }

    /// Compose this page as the single detail subtree of the existing
    /// route-style master/detail controller. Category selection stays local.
    pub fn view_in_master_detail(
        &mut self,
        controller: &AppAdaptiveMasterDetailController,
        master: View,
        options: &AppSettingsPageViewOptions<'_>,
        surfaces: AppMasterDetailSurfaces,
    ) -> View {
        let mut options = (*options).clone();
        options.header.route_can_dismiss |= !controller.is_wide() && controller.route().is_some();
        let detail = self.view_measured(&options);
        controller.view(
            &format!("{}.master-detail", self.key),
            master,
            detail,
            surfaces,
        )
    }

    /// Try the compact detail route first. A false result leaves ordinary
    /// router/back handling to the host.
    pub fn handle_master_detail_back(
        &self,
        command: &Command,
        controller: &mut AppAdaptiveMasterDetailController,
    ) -> bool {
        let requested = matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if *key == self.header_back_key());
        if !requested || controller.is_wide() {
            return false;
        }
        let Some(route) = controller.route() else {
            return false;
        };
        if route.is_reverse() {
            return true;
        }
        controller.back()
    }
}

fn rename_view_key(view: &mut View, old: &str, new: &str) {
    if view.key == old {
        view.key = new.to_owned();
    }
    for child in &mut view.children {
        rename_view_key(child, old, new);
    }
}

fn compact_action(key: &str, semantic_label: &str, icon: MaterialIcon, size: f32) -> View {
    let icon = View::new(
        format!("{key}.icon"),
        Widget::Icon {
            icon,
            size: 24.0,
            color: ColorRole::OnSurfaceVariant,
        },
    )
    .with_layout(Layout {
        absolute: Some(AbsolutePosition {
            left: (size - 24.0) / 2.0,
            top: (size - 24.0) / 2.0,
        }),
        ..Layout::default()
    })
    .with_semantics_excluded();
    View::new(
        key,
        Widget::HitTarget {
            label: semantic_label.to_owned(),
        },
    )
    .with_layout(Layout {
        width: Some(size),
        height: Some(size),
        ..Layout::default()
    })
    .with_hit_target_style(HitTargetStyle::new(
        ColorRole::OnSurface,
        size / 2.0,
        0.08,
        0.10,
        0.10,
    ))
    .with_children([icon])
}

fn labeled_action(
    key: &str,
    label: &str,
    icon: MaterialIcon,
    tonal: bool,
    desktop: bool,
    rtl: bool,
) -> View {
    let height = if desktop { 32.0 } else { 40.0 };
    let hit_height = if desktop { 32.0 } else { 48.0 };
    let color = if tonal {
        ColorRole::OnSecondaryContainer
    } else {
        ColorRole::Primary
    };
    let icon = View::new(
        format!("{key}.icon"),
        Widget::Icon {
            icon,
            size: 18.0,
            color,
        },
    )
    .with_semantics_excluded();
    let text = View::new(
        format!("{key}.label"),
        Widget::Text {
            text: label.to_owned(),
            size: if desktop { 13.0 } else { 14.0 },
            color,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        weight: 500.0,
        rtl: Some(rtl),
        line_height: desktop.then_some(18.0 / 13.0),
        platform_even_leading: desktop,
        ..TextFormat::default()
    })
    .with_semantics_excluded();
    let inset = if desktop && !tonal { 10.0 } else { 12.0 };
    let body = View::group(
        format!("{key}.body"),
        [
            spacer(&format!("{key}.inset-start"), Some(inset), None),
            icon,
            spacer(&format!("{key}.icon-gap"), Some(8.0), None),
            text,
            spacer(&format!("{key}.inset-end"), Some(inset), None),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        height: Some(height),
        rtl,
        ..Layout::default()
    })
    .with_semantics_excluded();
    let target = View::new(
        key,
        Widget::HitTarget {
            label: label.to_owned(),
        },
    )
    .with_layout(Layout {
        direction: Direction::Row,
        height: Some(hit_height),
        rtl,
        ..Layout::default()
    })
    .with_hit_target_style(
        HitTargetStyle::new(color, height / 2.0, 0.08, 0.10, 0.10).with_keyboard_focus_only(),
    )
    .with_children([body]);
    if tonal {
        View::new(
            format!("{key}.surface"),
            Widget::Surface {
                color: ColorRole::SecondaryContainer,
                radius: height / 2.0,
            },
        )
        .with_layout(Layout {
            direction: Direction::Row,
            height: Some(height),
            rtl,
            ..Layout::default()
        })
        .with_children([target])
    } else {
        target
    }
}

/// A label and a caller-owned control, arranged inline or stacked according to
/// the measured width and text scale. The supplied views keep their own keys
/// and text styles. Rebuild the row when its available width or scale changes.
pub struct AppSettingsControlRow {
    pub title: View,
    pub subtitle: Option<View>,
    pub control: View,
    pub control_width: f32,
}

impl AppSettingsControlRow {
    pub fn new(title: View, control: View) -> Self {
        Self {
            title,
            subtitle: None,
            control,
            control_width: 280.0,
        }
    }

    pub(crate) fn control_layout(width: f32, text_scale: f32, control_width: f32) -> (bool, f32) {
        let available = (width - 32.0).max(0.0);
        let label_min = 180.0 * text_scale.clamp(1.0, 1.5);
        let inline = available >= label_min + control_width.min(200.0) + 24.0;
        let trailing_width = control_width.min(if inline {
            available - label_min - 24.0
        } else {
            available
        });
        (inline, trailing_width)
    }

    pub fn view(&self, key: &str, width: f32, text_scale: f32, rtl: bool) -> View {
        self.view_with_visual_scale(key, width, text_scale, rtl, 1.0)
    }

    /// Uses physical-pixel sizing supplied by the hosting desktop window.
    pub fn view_with_visual_scale(
        &self,
        key: &str,
        width: f32,
        text_scale: f32,
        rtl: bool,
        unit: f32,
    ) -> View {
        self.view_with_environment(
            key,
            width,
            text_scale,
            rtl,
            unit,
            !cfg!(any(target_os = "android", target_os = "ios")),
        )
    }

    pub fn view_with_environment(
        &self,
        key: &str,
        width: f32,
        text_scale: f32,
        rtl: bool,
        unit: f32,
        desktop: bool,
    ) -> View {
        let (inline, trailing_width) =
            Self::control_layout(width / unit, text_scale, self.control_width / unit);
        let trailing_width = trailing_width * unit;
        // The desktop text theme supplies bodyLarge and bodySmall to direct
        // text labels. Composite labels and explicit typography stay intact.
        let label = |mut view: View, size: f32, height: f32| {
            if let Widget::Text { size: actual, .. } = &view.widget
                && *actual == size
                && view.text_format.is_none()
            {
                view.text_format = Some(TextFormat {
                    line_height: Some(height / size),
                    platform_even_leading: true,
                    ..TextFormat::default()
                });
            }
            view
        };
        let title = if desktop {
            label(self.title.clone(), 14.0, 20.0)
        } else {
            label(self.title.clone(), 16.0, 24.0)
        };
        let mut labels = vec![title];
        if let Some(subtitle) = &self.subtitle {
            labels.push(label(
                subtitle.clone(),
                12.0,
                if desktop { 18.0 } else { 16.0 },
            ));
        }
        let labels = View::group(format!("{key}.labels"), labels).with_layout(Layout {
            gap: 2.0 * unit,
            grow: if inline { 1.0 } else { 0.0 },
            rtl,
            ..Layout::default()
        });
        let control =
            View::group(format!("{key}.control"), [self.control.clone()]).with_layout(Layout {
                width: Some(trailing_width),
                rtl,
                ..Layout::default()
            });
        let body = View::group(format!("{key}.body"), [labels, control]).with_layout(Layout {
            direction: if inline {
                Direction::Row
            } else {
                Direction::Column
            },
            gap: if inline { 24.0 * unit } else { 12.0 * unit },
            grow: 1.0,
            rtl,
            ..Layout::default()
        });
        let horizontal = View::group(
            format!("{key}.horizontal"),
            [
                spacer(&format!("{key}.left"), Some(16.0 * unit), None),
                body,
                spacer(&format!("{key}.right"), Some(16.0 * unit), None),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            rtl,
            ..Layout::default()
        });
        let inset = if desktop { 8.0 } else { 12.0 } * unit;
        let minimum = if desktop && self.subtitle.is_some() {
            52.0
        } else {
            36.0
        };
        let pad = |side| {
            View::group(format!("{key}.{side}"), [])
                .with_layout(Layout {
                    height: Some(inset),
                    grow: 1.0,
                    ..Layout::default()
                })
                .with_semantics_excluded()
        };
        View::group(key, [pad("top"), horizontal, pad("bottom")]).with_layout(Layout {
            width: Some(width),
            min_height: minimum * unit + 2.0 * inset,
            ..Layout::default()
        })
    }
}

fn spacer(key: &str, width: Option<f32>, height: Option<f32>) -> View {
    View::group(key, [])
        .with_layout(Layout {
            width,
            height,
            ..Layout::default()
        })
        .with_semantics_excluded()
}

#[test]
fn section_card_preserves_rows_with_or_without_surface() {
    for (desktop, acrylic, radius, alpha) in [
        (true, false, 12.0, 1.0),
        (true, true, 12.0, 0.72),
        (false, false, 20.0, 0.72),
    ] {
        for use_card in [true, false] {
            let rows = [
                View::new("leading", Widget::Divider),
                View::text("first", "首行", 14.0),
                View::new("first-divider", Widget::Divider),
                View::new("second-divider", Widget::Divider),
                View::text("last", "末行", 14.0),
                View::new("trailing", Widget::Divider),
            ];
            let section = AppSettingsSectionCard::new("通知", rows)
                .use_card(use_card)
                .view_with_environment(
                    "section",
                    desktop,
                    false,
                    AppConsistentSize::default(),
                    acrylic,
                );
            let body = &section.children[1];
            assert_eq!(body.key, "section.body");
            assert_eq!(body.children.len(), 3);
            assert_eq!(body.children[0].key, "first");
            assert!(matches!(body.children[1].widget, Widget::Divider));
            assert_eq!(body.children[2].key, "last");
            if use_card {
                assert!(matches!(body.widget, Widget::Surface { radius: r, .. } if r == radius));
                assert_eq!(body.surface_alpha, Some(alpha));
                assert_eq!(body.clip_radii.unwrap().top_left, radius);
            } else {
                assert!(!matches!(body.widget, Widget::Surface { .. }));
                assert!(body.clip_radii.is_none());
            }
        }
    }
}
