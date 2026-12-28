//! FlutterDesign-owned controls and their input/paint state.
//!
//! Behavioral reference: the current Dart files under
//! `flutter-design/verification/nav-motion-rebased/lib/src/shared/`. Its package
//! metadata currently says 1.5.10+4054 but the live source takes precedence.
//! Citations to Apache-2.0 revision 9f282bf034600a51b8f2a01bbfef5c231a0c6e96
//! identify the files or platform contracts checked to match that revision.

mod app_window_titlebar;
mod attached;
mod capacity;
mod dialog;
mod dropdown;
mod editor;
mod file_picker;
mod geometry;
mod image_data;
#[cfg(feature = "image-editor")]
mod image_editor;
mod open_with;
mod seamless;
mod selection_chip;
mod signal;
mod slider;
mod text_button;
mod toast;
mod wavy_progress;

pub use app_window_titlebar::*;
pub use attached::*;
pub use capacity::*;
pub use dialog::*;
pub use dropdown::*;
pub use editor::*;
pub use file_picker::*;
pub use geometry::{StyledTextMeasure, TextMeasure, ViewportInsets};
pub use image_data::{AppRgbaImage, ImageEditError};
#[cfg(feature = "image-editor")]
pub use image_editor::*;
pub use open_with::*;
pub use seamless::*;
pub use selection_chip::*;
pub use signal::*;
pub use slider::*;
pub use text_button::*;
pub use toast::*;
pub use wavy_progress::*;

/// An explicit target overrides the platform's normal vertical padding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppSwitchTapTarget {
    ShrinkWrap,
    Padded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppSwitchOptions {
    pub touch: bool,
    pub tap_target: Option<AppSwitchTapTarget>,
    pub rtl: bool,
    pub autofocus: bool,
}

impl Default for AppSwitchOptions {
    fn default() -> Self {
        Self {
            touch: cfg!(any(target_os = "android", target_os = "ios")),
            tap_target: None,
            rtl: false,
            autofocus: false,
        }
    }
}

/// A controlled switch. Its label is the accessible name, not visible text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppSwitch {
    pub label: String,
    pub checked: bool,
    pub disabled: bool,
}

impl AppSwitch {
    pub fn new(label: impl Into<String>, checked: bool) -> Self {
        Self {
            label: label.into(),
            checked,
            disabled: false,
        }
    }

    pub fn view(self, key: impl Into<String>) -> ui_core::View {
        self.view_with_options(key, AppSwitchOptions::default())
    }

    pub fn view_with_options(
        self,
        key: impl Into<String>,
        options: AppSwitchOptions,
    ) -> ui_core::View {
        let padded = options
            .tap_target
            .map_or(options.touch, |t| t == AppSwitchTapTarget::Padded);
        let mut view = ui_core::View::new(
            key,
            ui_core::Widget::AppSwitch {
                label: self.label,
                checked: self.checked,
            },
        )
        .disabled(self.disabled)
        .with_layout(ui_core::Layout {
            width: Some(if options.touch { 60.0 } else { 52.0 }),
            height: Some(if padded { 48.0 } else { 32.0 }),
            rtl: options.rtl,
            ..Default::default()
        });
        view.switch_layout.autofocus = options.autofocus;
        view.switch_layout.touch = options.touch;
        view
    }

    /// A visible label and full-row hit target, preserving the host command key.
    pub fn labeled_view(self, key: impl Into<String>) -> ui_core::View {
        use crate::settings_tiles::{AppSettingsSwitchListTile, AppSettingsTile};
        let key = key.into();
        let tile = AppSettingsTile::new(self.label).disabled(self.disabled);
        let mut view = AppSettingsSwitchListTile::new(tile, self.checked).view(&key);
        view.key = key;
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui_render::Rect;

    #[test]
    fn controls_acceptance() {
        let mut slider = AppSlider::new(0.0);
        slider.divisions = Some(4);
        let bounds = Rect::new(0.0, 0.0, 240.0, 48.0);
        assert_eq!(slider.pointer_down(130.0, 24.0, bounds).changed, Some(0.5));
        assert_eq!(slider.pointer_up().ended, Some(0.5));
        slider.rtl = true;
        assert_eq!(slider.key(SliderKey::Left), Some(0.75));
        assert_eq!(AppSlider::format_value(1.5), "1.5");
        slider.value = 58.0;
        slider.max = 100.0;
        slider.divisions = Some(10);
        assert_eq!(slider.visual_fraction(), 0.6);
        assert_eq!(slider.semantics_value(), "58");

        let mut wavy = AppWavyProgressIndicator::linear(Some(0.5));
        wavy.advance(0.25, false);
        assert_eq!(wavy.phase(), 0.25);
        wavy.advance(0.25, true);
        assert_eq!(wavy.phase(), 0.25);
        assert_eq!(wavy.semantics_value().as_deref(), Some("50%"));

        let mut capacity = AppCircularCapacityIndicator::new(0.25);
        capacity.set_progress(0.9, true);
        assert_eq!(capacity.current_progress(), 0.9);
        assert_eq!(capacity.color_tier(), CapacityColorTier::Tertiary);
        assert_eq!(capacity.semantics_value(), "90%");

        let shape = AppAttachedCardShape::default();
        let bounds = Rect::new(20.0, 0.0, 180.0, 100.0);
        assert!(!shape.path(bounds).elements().is_empty());
        assert_eq!(AppAttachedCardPreset::Standard.connection_radius(), 23.0);

        let items = (0..10)
            .map(|i| AppDropdownItem::new(i, format!("item {i}")))
            .collect();
        let mut menu = AppAnchoredDropdown::new(items);
        menu.value = Some(8);
        menu.open(true);
        let trigger = Rect::new(20.0, 230.0, 160.0, 270.0);
        let layout = menu.geometry(
            trigger,
            Rect::new(0.0, 0.0, 320.0, 300.0),
            ViewportInsets::default(),
            false,
        );
        assert!(!layout.opens_below);
        assert_eq!(
            menu.pointer_up(ui_render::Point::new(30.0, 162.0), &layout, true),
            Some(DropdownOutput::Selected(8))
        );

        let mut card = AppSeamlessCard::default();
        assert!(card.open(
            Rect::new(10.0, 20.0, 110.0, 70.0),
            Rect::new(0.0, 0.0, 800.0, 600.0),
            ViewportInsets::default(),
            true
        ));
        assert_eq!(
            card.snapshot().unwrap().rect,
            Rect::new(60.0, 16.0, 740.0, 584.0)
        );
        assert!(!card.source_visible());
        assert_eq!(card.barrier_tap(true), Some(SeamlessEvent::Closed));

        let mut input = AppMaterialNameDialog::new("新建", "名称", "取消", "创建");
        assert_eq!(input.submit(), None);
        assert_eq!(input.error.as_deref(), Some("名称不能为空"));
        input.set_text("  示例  ");
        assert_eq!(input.submit().as_deref(), Some("示例"));

        let mut toasts = AppToastController::new();
        let id = toasts.show("完成");
        let mut host = AppToastHost::new();
        host.advance(&mut toasts, 1.0, false);
        assert_eq!(
            host.activate(&toasts, id),
            Some(ToastAction::OpenDetail(id))
        );
        host.advance(&mut toasts, 10.0, false);
        assert_eq!(toasts.items().len(), 1);
        host.resume(id);
        assert_eq!(
            host.advance(&mut toasts, 5.0, false),
            vec![ToastAction::Dismissed(id)]
        );

        let mut editor = AppTextEditor::new("A😀");
        editor.has_save = true;
        assert_eq!(editor.character_count(), 3);
        assert_eq!(
            editor.apply(TextEditorInput::Insert("x".into())),
            Some(TextEditorOutput::Changed("A😀x".into()))
        );
        assert_eq!(
            editor.apply(TextEditorInput::Undo),
            Some(TextEditorOutput::Changed("A😀".into()))
        );
        assert_eq!(
            editor.apply(TextEditorInput::Save),
            Some(TextEditorOutput::Save("A😀".into()))
        );

        let filter = AppFileFilter {
            label: "图片".into(),
            extensions: vec!["jpg".into()],
        };
        assert!(filter.accepts("PHOTO.JPG"));
        let mut picker = AppFilePickerButton::default();
        picker.initial_directory = Some("/start".into());
        let initial = picker.open();
        assert_eq!(initial, vec![FileBrowserRequest::Roots]);
        let dialog = picker.dialog.as_mut().unwrap();
        assert_eq!(
            dialog.apply(FileBrowserResponse::Roots(Ok(vec!["/".into()]))),
            Some(FileBrowserRequest::List {
                id: 1,
                path: "/start".into()
            })
        );
        let request = dialog.open_directory("/next".into());
        assert_eq!(
            request,
            FileBrowserRequest::List {
                id: 2,
                path: "/next".into()
            }
        );
        dialog.apply(FileBrowserResponse::List {
            id: 1,
            result: Ok(vec![]),
        });
        assert!(dialog.loading);
        let entry = AppFileEntry {
            path: "/next/a.jpg".into(),
            name: "a.jpg".into(),
            is_directory: false,
            size: Some(12),
            modified: None,
        };
        dialog.apply(FileBrowserResponse::List {
            id: 2,
            result: Ok(vec![entry.clone()]),
        });
        dialog.activate(0);
        assert_eq!(picker.confirm(), Some(entry));

        let mut opener = AppMoreWaysToOpenButton::new("/next/a.jpg");
        assert!(matches!(
            opener.start(),
            Some(OpenWithRequest::Query { id: 1, .. })
        ));
        let handler = AppOpenWithEntry {
            id: "opaque".into(),
            label: "应用".into(),
            detail: None,
            icon: None,
        };
        assert_eq!(
            opener.apply(OpenWithResponse::Query {
                id: 1,
                result: Ok(vec![handler.clone()])
            }),
            Some(OpenWithOutput::Choose)
        );
        assert!(matches!(
            opener.choose(0),
            Some(OpenWithRequest::Open { id: 1, .. })
        ));
        assert_eq!(
            opener.apply(OpenWithResponse::Open {
                id: 1,
                result: Ok(())
            }),
            Some(OpenWithOutput::Opened(handler))
        );
    }

    #[cfg(feature = "image-editor")]
    #[test]
    fn image_editor_exports_transformed_pixels() {
        let image = AppRgbaImage::new(
            2,
            2,
            vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ],
        )
        .unwrap();
        let mut image_editor = AppImageViewerEditor::new(image);
        image_editor.perform(ImageEditAction::RotateRight).unwrap();
        let rotated = image_editor.export_rgba().unwrap();
        assert_eq!(
            rotated.rgba,
            vec![
                0, 0, 255, 255, 255, 0, 0, 255, 255, 255, 255, 255, 0, 255, 0, 255
            ]
        );
        assert!(
            image_editor
                .export_png()
                .unwrap()
                .starts_with(b"\x89PNG\r\n\x1a\n")
        );
        image_editor.state.rotation_quarter_turns = 0;
        image_editor.state.saturation = 0.0;
        let grayscale = image_editor.export_rgba().unwrap();
        assert_eq!(&grayscale.rgba[0..4], &[54, 54, 54, 255]);
        image_editor.state.zoom = 2.0;
        let cropped = image_editor.export_rgba().unwrap();
        assert_eq!((cropped.width, cropped.height), (1, 1));
    }
}
