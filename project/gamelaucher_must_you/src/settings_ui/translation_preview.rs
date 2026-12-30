//! Screen translation profile actions and the local OCR preview route.
use super::*;
use crate::{
    game_launcher_layout::{
        DESKTOP_LAYOUT, MaterialButton, MaterialIconButton, adaptive_horizontal_padding,
        adaptive_vertical_padding, centered_row, flex_spacer, spacer, vertical_spacer,
    },
    screen_translation::LocalImagePreview,
};
use rustui::{
    core::AbsolutePosition,
    flutterdesign::{
        feedback::AppRadio,
        layouts::{AppAspectFit, AppAspectRatio},
        settings::{AppMasterDetailSelectionTile, AppPageHeader},
    },
    material::AppButtonSize,
};

impl SettingsUi {
    pub(crate) fn preview_visible(&self) -> bool {
        self.translation_tests.preview.is_some()
    }

    pub(crate) fn poll_translation(&mut self) -> bool {
        if let Some(picker) = &mut self.image_picker {
            let changed = picker.poll();
            let Some(result) = picker.take_result() else {
                return changed;
            };
            let profile = self.image_picker.take().unwrap().profile;
            match result {
                Ok(Some(path)) => {
                    self.translation_tests
                        .start_image(profile, &self.secret_store, path)
                }
                Ok(None) => {}
                Err(error) => self
                    .translation_tests
                    .report_picker_error(profile.id, error),
            }
            return true;
        }
        if self.translation_tests.is_busy()
            && CATEGORIES[self.page.selected()].0 != "screenTranslation"
        {
            self.translation_tests.leave();
            return true;
        }
        self.translation_tests.poll()
    }

    pub(super) fn profile_rows(
        &self,
        profile: &ScreenTranslationProfile,
        selected: bool,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> Vec<View> {
        let id = &profile.id;
        let key = format!("translation.profile.select.{id}.radio");
        let radio = AppRadio::new(id, profile.display_name(), selected);
        let provider = View::new(
            format!("{key}.provider"),
            Widget::Icon {
                icon: if profile.provider == "luna-http" {
                    MaterialIcon::ComputerOutlined
                } else {
                    MaterialIcon::CloudOutlined
                },
                size: 24.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )
        .with_layout(Layout {
            width: Some(24.0),
            height: Some(24.0),
            ..Default::default()
        });
        let tile = AppMasterDetailSelectionTile::new(profile.display_name())
            .subtitle(format!(
                "{} · {} · {}",
                profile.provider_label(),
                profile.ocr_mode_label(),
                profile.endpoint_label()
            ))
            .trailing(provider)
            .radio_view(&key, &radio, DESKTOP_LAYOUT);
        let mut rows = vec![tile];
        let active = self
            .translation_tests
            .testing()
            .or_else(|| self.image_picker.as_ref().map(|p| p.profile.id.as_str()));
        let mut action = |key: String, label: &str, icon: MaterialIcon, loading: bool| {
            if DESKTOP_LAYOUT {
                let mut button = MaterialButton::new(key, label, ButtonStyle::Text)
                    .icon(icon)
                    .disabled(active.is_some())
                    .loading(loading)
                    .view();
                let size = measure_styled(font, theme, label, 13.0, None, button.text_format);
                button.layout.width = Some(size.width.ceil() + 46.0);
                button
            } else {
                AppExpressiveButton::new(label, ButtonStyle::Text)
                    .size(AppButtonSize::Small)
                    .icon(icon)
                    .loading(loading)
                    .disabled(active.is_some())
                    .measured_icon_view(&key, font, theme.config.text_scale, width)
            }
        };
        let test = action(
            format!("translation.profile.test.{id}"),
            "测试",
            MaterialIcon::WifiTethering,
            active == Some(id),
        );
        let mut buttons = vec![
            test,
            MaterialIconButton::new(
                format!("translation.profile.edit.{id}"),
                "编辑",
                MaterialIcon::EditOutlined,
            )
            .page_action(),
            MaterialIconButton::new(
                format!("translation.profile.delete.{id}"),
                "删除",
                MaterialIcon::DeleteOutline,
            )
            .page_action(),
        ];
        let line = |name: &str, mut children: Vec<View>| {
            let key = format!("translation.profile.{name}.{id}");
            children.insert(0, flex_spacer(format!("{key}.leading")));
            children.push(spacer(format!("{key}.end"), 8.0));
            View::group(key, children).with_layout(Layout {
                direction: Direction::Row,
                width: Some(width),
                ..Default::default()
            })
        };
        if profile.ocr_mode == "on-device" {
            let image = action(
                format!("screen-translation-image-test-{id}"),
                "图片实测",
                MaterialIcon::ImageSearchOutlined,
                false,
            );
            let used: f32 = buttons
                .iter()
                .chain([&image])
                .map(|v| v.layout.width.unwrap_or(48.0))
                .sum();
            if used + 64.0 > width {
                rows.push(line("image", vec![image]));
            } else {
                buttons.insert(0, image);
            }
        }
        rows.push(line("actions", buttons));
        rows.push(vertical_spacer(format!("translation.profile.actions.{id}.bottom"), 6.0));
        rows.push(
            View::group(
                format!("{key}.line"),
                [
                    spacer(format!("{key}.indent"), 56.0),
                    divider(format!("{key}.divider")),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                ..Default::default()
            }),
        );
        rows
    }
}

fn divider(key: String) -> View {
    View::new(key, Widget::Divider).with_layout(Layout {
        height: Some(1.0),
        grow: 1.0,
        ..Default::default()
    })
}

pub(super) fn page(
    image: &LocalImagePreview,
    width: f32,
    height: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let header = AppPageHeader::new("本机 OCR 图片实测").view(
        "local-ocr-preview-header",
        DESKTOP_LAYOUT,
        0.0,
        true,
    );
    let inner = (width.min(1200.0) - 2.0 * adaptive_horizontal_padding(width)).max(1.0);
    let inset = adaptive_vertical_padding(width);
    let language = if image.language.is_empty() {
        "自动语言"
    } else {
        &image.language
    };
    let summary = format!(
        "{} · {} · {} 个真实文字框",
        image.engine,
        language,
        image.result.regions.len()
    );
    let mut children = vec![
        text(
            "local-ocr-summary",
            &summary,
            16.0,
            ColorRole::OnSurface,
            true,
        ),
        vertical_spacer("local-ocr-caption-gap", 4.0),
        text(
            "local-ocr-caption",
            "深色不透明区域已覆盖原文字像素，区域内显示逐框翻译结果。",
            14.0,
            ColorRole::OnSurface,
            false,
        ),
        vertical_spacer("local-ocr-image-gap", 16.0),
        centered_row(
            "local-ocr-center",
            canvas(image, inner.min(960.0), theme, font),
            inner,
        ),
        vertical_spacer("local-ocr-results-gap", 16.0),
    ];
    for (index, region) in image.result.regions.iter().enumerate() {
        let key = format!("local-ocr-row-{index}");
        let status = if region.source_text.trim() == region.translated_text.trim() {
            "unchanged-confirmed"
        } else {
            "translated"
        };
        children.extend([
            divider(format!("{key}.divider")),
            vertical_spacer(format!("{key}.top"), 12.0),
            text(
                &format!("{key}.translation"),
                &region.translated_text,
                16.0,
                ColorRole::OnSurface,
                false,
            ),
            text(
                &format!("{key}.original"),
                &format!(
                    "{}\n{} · {status}",
                    region.source_text, region.coordinate_source
                ),
                14.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
            vertical_spacer(format!("{key}.bottom"), 12.0),
        ]);
    }
    let content = View::group("local-ocr-list", children).with_layout(Layout {
        width: Some(inner),
        stretch_children: true,
        ..Default::default()
    });
    let scroll = View::new("local-ocr-scroll", Widget::Scroll)
        .with_layout(Layout {
            width: Some(width),
            grow: 1.0,
            ..Default::default()
        })
        .with_children([centered_row("local-ocr-adaptive", content, width)]);
    View::new(
        "local-ocr-preview-page",
        Widget::Surface {
            color: ColorRole::Surface,
            radius: 0.0,
        },
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        ..Default::default()
    })
    .with_children([
        header,
        vertical_spacer("local-ocr-top", inset),
        scroll,
        vertical_spacer("local-ocr-bottom", inset),
    ])
}

fn canvas(image: &LocalImagePreview, width: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
    let aspect = AppAspectRatio::new(image.width as f32 / image.height as f32);
    let available = Size::new(width, f32::INFINITY);
    let bounds = aspect.dimensions(available);
    let mut layers = vec![
        View::new(
            "local-ocr-image",
            Widget::RasterImage {
                width: image.width as u16,
                height: image.height as u16,
                rgba: image.rgba.clone(),
            },
        )
        .with_layout(Layout {
            width: Some(bounds.width),
            height: Some(bounds.height),
            absolute: Some(AbsolutePosition::default()),
            ..Default::default()
        }),
    ];
    for (index, region) in image.result.regions.iter().enumerate() {
        let key = format!("local-ocr-box-{index}");
        let width = region.width as f32 * bounds.width;
        let height = region.height as f32 * bounds.height;
        let inset = 1.0_f32.min(width.min(height) / 2.0);
        let mut cover = View::new(
            &key,
            Widget::Surface {
                color: ColorRole::InverseSurface,
                radius: 0.0,
            },
        )
        .with_surface_color([18, 19, 23, 255])
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            padding: inset,
            absolute: Some(AbsolutePosition {
                left: region.x as f32 * bounds.width,
                top: region.y as f32 * bounds.height,
            }),
            ..Default::default()
        });
        let inside = Size::new(width - inset * 2.0, height - inset * 2.0);
        if inside.width > 0.0 && inside.height > 0.0 {
            let format = TextFormat {
                font_size: Some(14.0),
                line_height: Some(20.0 / 14.0),
                weight: 600.0,
                ..Default::default()
            };
            let label = text(
                &format!("{key}.label"),
                &region.translated_text,
                14.0,
                ColorRole::InverseOnSurface,
                false,
            )
            .with_text_format(format);
            let natural = measure_styled(
                font,
                theme,
                &region.translated_text,
                14.0,
                None,
                Some(format),
            );
            let fitted = AppAspectRatio::new(inside.width / inside.height)
                .fitted(
                    AppAspectFit::ScaleDown,
                    Size::new(natural.width.ceil(), natural.height.ceil()),
                    label,
                )
                .view(&format!("{key}.fit"), inside);
            cover = cover.with_children([fitted]);
        }
        layers.push(cover);
    }
    aspect
        .with_child(View::group("local-ocr-stack", layers))
        .view("local-ocr-preview-canvas", available)
}
