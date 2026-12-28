//! Nyxuri Shell settings navigation, composed with the shared detail controller.
use super::{AppMasterDetailSelectionTile, AppMasterDetailSelectionTransition};
use crate::layouts::{
    AppAdaptiveMasterDetailController, AppMasterDetailSurface, AppMasterDetailSurfaces,
};
use ui_core::{ColorRole, Layout, MaterialIcon, View, Widget};

pub struct AppNexusSettingsPage;

impl AppNexusSettingsPage {
    /// Use the same controller for the compact route and the wide detail pane.
    pub fn view(
        key: &str,
        controller: &AppAdaptiveMasterDetailController,
        navigation: View,
        detail: View,
    ) -> View {
        let transparent = AppMasterDetailSurface::rgba([0; 4]);
        controller.view(
            key,
            navigation,
            detail,
            AppMasterDetailSurfaces {
                master: AppMasterDetailSurface::role(ColorRole::SurfaceContainerLow),
                pane: transparent,
                route: transparent,
                scaffold: None,
            },
        )
    }

    pub fn filter<'a>(
        query: &str,
        destinations: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>,
    ) -> Vec<usize> {
        let q = query.trim().to_lowercase();
        destinations
            .into_iter()
            .enumerate()
            .filter_map(|(i, (title, subtitle, keywords))| {
                (q.is_empty()
                    || format!("{title} {subtitle} {keywords}")
                        .to_lowercase()
                        .contains(&q))
                .then_some(i)
            })
            .collect()
    }

    pub fn preference_groups(page: &mut View) {
        for section in &mut page.children {
            let Some(body) = section
                .children
                .iter_mut()
                .find(|v| v.key.ends_with(".body"))
            else {
                continue;
            };
            let mut items = std::mem::take(&mut body.children);
            if items.len() == 1
                && (items[0].key.ends_with(":nav-settings-body")
                    || items[0].key.ends_with(":background-settings"))
            {
                items = std::mem::take(&mut items[0].children);
            }
            items.retain(|v| !v.key.contains(".divider.") && !v.key.contains(".inner-divider."));
            let last = items.len().saturating_sub(1);
            let rows = items.into_iter().enumerate().map(|(index, item)| {
                let top = if index == 0 { 28.0 } else { 4.0 };
                let bottom = if index == last { 28.0 } else { 4.0 };
                let corners = ui_core::CornerRadii {
                    top_left: top,
                    top_right: top,
                    bottom_left: bottom,
                    bottom_right: bottom,
                };
                View::new(
                    format!("{}.connected", item.key),
                    Widget::Surface {
                        color: ColorRole::SurfaceContainer,
                        radius: 4.0,
                    },
                )
                .with_surface_radii(corners)
                .with_clip_radii(corners)
                .with_children([item])
            });
            *body = View::group(body.key.clone(), rows).with_layout(Layout {
                gap: 2.0,
                ..Layout::default()
            });
            section.layout.gap = 6.0;
        }
    }

    pub fn navigation_width(width: f64) -> f64 {
        if width < 840.0 {
            width
        } else {
            (width * 0.28).round().clamp(280.0, 412.0) + 32.0
        }
    }

    pub fn destination(
        key: &str,
        title: &str,
        subtitle: &str,
        symbol: MaterialIcon,
        active: bool,
        motion: &AppMasterDetailSelectionTransition,
    ) -> View {
        let icon = View::new(
            format!("{key}.badge"),
            Widget::Surface {
                color: if active {
                    ColorRole::Primary
                } else {
                    ColorRole::SecondaryContainer
                },
                radius: 18.0,
            },
        )
        .with_layout(Layout {
            width: Some(36.0),
            height: Some(36.0),
            ..Layout::default()
        })
        .with_children([View::new(
            format!("{key}.icon"),
            Widget::Icon {
                icon: symbol,
                size: 20.0,
                color: if active {
                    ColorRole::OnPrimary
                } else {
                    ColorRole::OnSecondaryContainer
                },
            },
        )]);
        let row = AppMasterDetailSelectionTile::new(title)
            .subtitle(subtitle)
            .leading(icon)
            .min_tile_height(68.0)
            .view(key, motion, false);
        return View::new(
            format!("{key}.outer"),
            Widget::Surface {
                color: if active {
                    ColorRole::SecondaryContainer
                } else {
                    ColorRole::SurfaceContainerHigh
                },
                radius: if active { 32.0 } else { 16.0 },
            },
        )
        .with_children([row]);
    }
}
