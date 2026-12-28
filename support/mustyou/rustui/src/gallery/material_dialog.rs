use ui_core::{ButtonStyle, ColorRole, Command, Size, View, Widget};
use ui_flutterdesign::controls::{
    AppDialogAction, AppDialogViewport, AppMaterialDialog, AppMaterialDialogModal,
    AppMaterialDialogMotion, AppMaterialModalEvent, DialogChildMetrics, DialogPresentation,
    show_app_material_dialog_with_motion,
};
use ui_material3::{Theme, measure};
use ui_render::{CpuRenderer, Size as DrawSize};

pub(super) const OPEN: &str = "reference.material-dialog.open";
pub(super) const BASE: &str = "reference.material-dialog";
const CANCEL: &str = "reference.material-dialog/cancel";
const CONFIRM: &str = "reference.material-dialog/confirm";
const TITLE: &str = "Confirm a sample action";
const BODY: &str = "Confirm to record a result, or cancel to return to the component gallery.";
const PREVIEW_WIDTH: f64 = 360.0;
const MIN_METRICS: DialogChildMetrics = DialogChildMetrics {
    icon_height: None,
    title_height: 32.0,
    content_height: 80.0,
    actions_height: 48.0,
};

pub(super) struct DialogPreview {
    pub modal: Option<AppMaterialDialogModal>,
    confirmed: bool,
    metrics: DialogChildMetrics,
}

pub(super) struct DialogUpdate {
    pub restore_focus: bool,
    pub closed: Option<AppMaterialDialogModal>,
}

impl Default for DialogPreview {
    fn default() -> Self {
        Self {
            modal: None,
            confirmed: false,
            metrics: MIN_METRICS,
        }
    }
}

impl DialogPreview {
    pub fn entry(&self) -> View {
        View::group(
            "reference.material-dialog.entry",
            [
                View::button(OPEN, "Open Material dialog", ButtonStyle::Tonal),
                text(
                    "reference.material-dialog.feedback",
                    if self.confirmed {
                        "Material dialog confirmed"
                    } else {
                        "No confirmation yet"
                    },
                    14.0,
                    false,
                ),
            ],
        )
    }

    pub fn open(
        &mut self,
        presentation: DialogPresentation,
        reduced_motion: bool,
        previous_focus: Option<String>,
        motion: AppMaterialDialogMotion,
    ) {
        let mut dialog = show_app_material_dialog_with_motion(
            presentation,
            reduced_motion,
            previous_focus,
            motion,
        );
        // FlutterDesign's AppTheme uses black54. The unthemed route retains its
        // separate black50 fallback.
        dialog.apply_app_barrier(false);
        if presentation == DialogPresentation::Mobile {
            dialog.route.mobile_radius = 20.0;
        }
        self.modal = Some(dialog);
    }

    pub fn contains_key(key: &str) -> bool {
        key.strip_prefix(BASE)
            .is_some_and(|suffix| suffix.starts_with('/'))
    }

    pub fn measure(&mut self, viewport_size: Size, theme: &Theme, renderer: &mut CpuRenderer) {
        let Some(modal) = &self.modal else {
            return;
        };
        let viewport = AppDialogViewport::new(viewport_size);
        let Some(geometry) = modal.geometry(viewport, DrawSize::new(PREVIEW_WIDTH, 0.0)) else {
            return;
        };
        let content_width = Some((geometry.body.width() - 48.0).max(0.0) as f32);
        let height = |renderer: &mut CpuRenderer, text, size| {
            f64::from(
                measure(renderer, theme, text, size, content_width)
                    .height
                    .ceil(),
            )
        };
        self.metrics = DialogChildMetrics {
            title_height: height(renderer, TITLE, 24.0).max(MIN_METRICS.title_height),
            content_height: height(renderer, BODY, 14.0).max(MIN_METRICS.content_height),
            ..MIN_METRICS
        };
    }

    pub fn mount(&self, host: View, viewport_size: Size) -> View {
        let Some(modal) = &self.modal else {
            return host;
        };
        let viewport = AppDialogViewport::new(viewport_size);
        let metrics = self.metrics;
        let Some(width_probe) = modal.geometry(viewport, DrawSize::new(PREVIEW_WIDTH, 0.0)) else {
            return host;
        };
        let actions = vec![
            AppDialogAction {
                view: View::button(CANCEL, "Cancel", ButtonStyle::Text),
                width: 76.0,
            },
            AppDialogAction {
                view: View::button(CONFIRM, "Confirm", ButtonStyle::Text),
                width: 88.0,
            },
        ];
        let intrinsic = DrawSize::new(
            PREVIEW_WIDTH,
            AppMaterialDialog::intrinsic_height(width_probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = modal.geometry(viewport, intrinsic) else {
            return host;
        };
        let size = Size::new(snapshot.body.width() as f32, snapshot.body.height() as f32);
        let dialog = AppMaterialDialog {
            semantic_title: TITLE.into(),
            ..AppMaterialDialog::default()
        };
        let child = dialog.view(
            BASE,
            size,
            metrics,
            None,
            text("reference.material-dialog/title", TITLE, 24.0, true),
            text("reference.material-dialog/body", BODY, 14.0, false),
            actions,
        );
        modal.mount(BASE, host, child, viewport, intrinsic)
    }

    pub fn apply(&mut self, events: Vec<AppMaterialModalEvent>) -> DialogUpdate {
        let mut closed = false;
        let mut restore_focus = false;
        for event in events {
            match event {
                AppMaterialModalEvent::Command(Command::Click { key })
                    if key == CONFIRM || key == CANCEL =>
                {
                    let Some(modal) = &mut self.modal else {
                        continue;
                    };
                    let result = modal.dismiss();
                    if !result.is_empty() && key == CONFIRM {
                        self.confirmed = true;
                    }
                    restore_focus |= result.contains(&AppMaterialModalEvent::DismissStarted);
                    closed |= result.contains(&AppMaterialModalEvent::Closed);
                }
                AppMaterialModalEvent::DismissStarted => restore_focus = true,
                AppMaterialModalEvent::Closed => closed = true,
                _ => {}
            }
        }
        DialogUpdate {
            restore_focus,
            closed: if closed { self.modal.take() } else { None },
        }
    }
}

fn text(key: &str, value: &str, size: f32, heading: bool) -> View {
    View::new(
        key,
        Widget::Text {
            text: value.to_owned(),
            size,
            color: ColorRole::OnSurface,
            heading,
        },
    )
}
