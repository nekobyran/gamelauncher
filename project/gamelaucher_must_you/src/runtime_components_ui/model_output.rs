use super::*;
use rustui::flutterdesign::controls::{
    AppMaterialPrompt, AppMaterialPromptEvent, AppMaterialPromptModal, AppMaterialTextInputDialog,
};
use std::path::{Path, PathBuf};

const OUTPUT: &str = "runtime-model-output";

pub(super) fn model_supported(descriptor: &RuntimeComponentDescriptor) -> bool {
    cfg!(all(target_os = "windows", target_arch = "x86_64"))
        && matches!(descriptor.id, "rife" | "realesrgan")
        && descriptor.trusted_release.is_some()
        && descriptor.blocker.is_none()
        && target_support_message(descriptor).is_none()
}

pub(super) struct ModelOutput {
    id: &'static str,
    inputs: Vec<PathBuf>,
    modal: AppMaterialPromptModal,
}

impl ModelOutput {
    pub(super) fn new(
        descriptor: &RuntimeComponentDescriptor,
        inputs: Vec<PathBuf>,
        reduced: bool,
        motion: AppMaterialDialogMotion,
    ) -> Self {
        let name = if descriptor.id == "rife" {
            "rife-middle.png"
        } else {
            "realesrgan-2x.png"
        };
        let initial = inputs[0].with_file_name(name);
        let mut dialog = AppMaterialTextInputDialog::new(
            format!("保存 {} 输出 PNG", descriptor.display_name),
            "新 PNG 文件完整路径",
        );
        dialog.set_text(initial.to_string_lossy().into_owned());
        dialog.confirm_label = "保存".into();
        let mut modal = dialog
            .try_into_modal_with_motion(
                crate::game_launcher_layout::DIALOG_PRESENTATION,
                reduced,
                Some(format!("runtime-process-{}", descriptor.id)),
                motion,
            )
            .expect("single-line output path");
        modal.modal.apply_app_barrier(false);
        Self {
            id: descriptor.id,
            inputs,
            modal,
        }
    }

    pub(super) fn mount(
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        self.modal.mount_measured(
            OUTPUT,
            host,
            AppDialogViewport::new(Size::new(width, height)),
            font,
            theme.config.text_scale,
        )
    }

    pub(super) fn animating(&self) -> bool {
        self.modal.is_animating()
    }

    pub(super) fn advance(&mut self, elapsed: Duration, reduced: bool) -> bool {
        self.modal.modal.reduce_motion = reduced;
        self.modal
            .advance(elapsed.as_secs_f64())
            .contains(&AppMaterialPromptEvent::Closed)
    }
}

impl RuntimeComponentsUi {
    pub(super) fn model_action(
        &mut self,
        id: &str,
        verify: bool,
        reduced: bool,
        motion: AppMaterialDialogMotion,
    ) -> bool {
        let Some(descriptor) = component(id).filter(|item| model_supported(item)) else {
            return false;
        };
        if self.transfer_busy(id) {
            return false;
        }
        if verify {
            self.schedule(
                id,
                Transfer::Model {
                    inputs: Vec::new(),
                    output: None,
                },
                TaskPhase::Queued,
            );
        } else {
            self.pick_model_files(descriptor, reduced, motion);
        }
        true
    }

    pub(super) fn output_command(&mut self, command: &Command) {
        let Some(state) = self.model_output.as_mut() else {
            return;
        };
        let events = match command {
            Command::Back => state.modal.system_back(),
            Command::ChangeText { key, value } if key == "runtime-model-output/field" => {
                if let AppMaterialPrompt::Text(field) = &mut state.modal.prompt {
                    field.set_text(value.clone());
                }
                return;
            }
            Command::Click { key } => {
                if key == "runtime-model-output/confirm"
                    && let AppMaterialPrompt::Text(field) = &mut state.modal.prompt
                {
                    let path = Path::new(field.text.trim());
                    if !path.is_absolute()
                        || !path
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                    {
                        field.error = Some("请填写新 PNG 文件的完整路径".into());
                        return;
                    }
                }
                state
                    .modal
                    .semantic_activate(OUTPUT, key)
                    .unwrap_or_default()
            }
            _ => return,
        };
        let id = state.id;
        let mut submitted = None;
        let mut closed = false;
        for event in events {
            match event {
                AppMaterialPromptEvent::Submitted(path) => {
                    submitted = Some(Transfer::Model {
                        inputs: state.inputs.clone(),
                        output: Some(path.into()),
                    });
                }
                AppMaterialPromptEvent::Closed => closed = true,
                _ => {}
            }
        }
        if closed {
            self.model_output = None;
        }
        if let Some(transfer) = submitted {
            self.schedule(id, transfer, TaskPhase::Queued);
        }
    }
}
