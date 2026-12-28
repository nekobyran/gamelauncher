use super::*;
use rustui::{
    core::{Input, KeyInput},
    flutterdesign::controls::{
        AppFileFilter, AppFilePickerButton, AppFilePickerMotion, FilePickerEvent, FilePickerReply,
        IoAppFileBrowserPlatform,
    },
};
use std::path::PathBuf;

const MANIFEST_PICKER: &str = "runtime-import-manifest-picker";
const ARTIFACT_PICKER: &str = "runtime-import-artifact-picker";

enum PickStep {
    Manifest,
    Artifact(PathBuf),
    Model(Vec<PathBuf>),
}

pub(super) struct ImportPicker {
    component_id: &'static str,
    step: PickStep,
    button: AppFilePickerButton,
    motion: AppFilePickerMotion,
    reduce_motion: bool,
    dialog_motion: AppMaterialDialogMotion,
    sender: Sender<FilePickerReply>,
    receiver: Receiver<FilePickerReply>,
    pending: usize,
}

impl ImportPicker {
    fn base(&self) -> &'static str {
        match &self.step {
            PickStep::Manifest => MANIFEST_PICKER,
            PickStep::Artifact(_) => ARTIFACT_PICKER,
            PickStep::Model(inputs) if inputs.is_empty() => "runtime-model-input-first",
            PickStep::Model(_) => "runtime-model-input-second",
        }
    }

    pub(super) fn pending(&self) -> bool {
        self.pending > 0
    }

    pub(super) fn animating(&self) -> bool {
        self.motion.is_animating()
    }

    pub(super) fn advance(&mut self, elapsed: Duration, reduced: bool) {
        self.reduce_motion = reduced;
        self.motion.sync_picker(&self.button, reduced);
        self.motion.advance(elapsed);
    }

    pub(super) fn mount(&self, host: View, width: f32, height: f32) -> View {
        self.button.mount_with_motion(
            self.base(),
            host,
            Size::new(width, height),
            DESKTOP_LAYOUT,
            Some(&self.motion),
        )
    }
}

impl RuntimeComponentsUi {
    pub(super) fn begin_import(
        &mut self,
        id: &str,
        reduced: bool,
        motion: AppMaterialDialogMotion,
    ) -> bool {
        let Some(descriptor) = component(id) else {
            return false;
        };
        if !descriptor.supports_platform(client_target().0) || self.transfer_busy(id) {
            return false;
        }
        self.dialog = None;
        self.input_error = None;
        self.pick_file(descriptor, PickStep::Manifest, reduced, motion);
        true
    }

    pub(super) fn pick_model_files(
        &mut self,
        descriptor: &'static RuntimeComponentDescriptor,
        reduced: bool,
        motion: AppMaterialDialogMotion,
    ) {
        self.input_error = None;
        self.pick_file(descriptor, PickStep::Model(Vec::new()), reduced, motion);
    }

    fn pick_file(
        &mut self,
        descriptor: &'static RuntimeComponentDescriptor,
        step: PickStep,
        reduced: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) {
        let mut button = AppFilePickerButton::default();
        let previous = match &step {
            PickStep::Artifact(path) => {
                button.browse_label = "选择与清单、平台和 ABI 匹配的引擎或模型文件".into();
                Some(path)
            }
            PickStep::Manifest => {
                button.browse_label = format!(
                    "选择 {} 的 runtime-component-manifest.json",
                    descriptor.display_name
                );
                button.filters = vec![AppFileFilter {
                    label: "清单 JSON".into(),
                    extensions: vec!["json".into()],
                }];
                None
            }
            PickStep::Model(inputs) => {
                button.browse_label = if descriptor.id == "realesrgan" {
                    "选择需要 2 倍超分的本地图像"
                } else if inputs.is_empty() {
                    "按时间顺序选择第 1 帧"
                } else {
                    "按时间顺序选择第 2 帧"
                }
                .into();
                button.filters = vec![AppFileFilter {
                    label: "图片".into(),
                    extensions: ["png", "jpg", "jpeg", "webp", "bmp"]
                        .into_iter()
                        .map(str::to_owned)
                        .collect(),
                }];
                inputs.last()
            }
        };
        button.initial_directory = previous
            .and_then(|path| path.parent())
            .map(|p| p.to_string_lossy().into_owned());
        let mut motion = AppFilePickerMotion::new_for_presentation(DESKTOP_LAYOUT, reduced);
        motion.set_motion(dialog_motion);
        let (sender, receiver) = mpsc::channel();
        let mut picker = ImportPicker {
            component_id: descriptor.id,
            step,
            button,
            motion,
            reduce_motion: reduced,
            dialog_motion,
            sender,
            receiver,
            pending: 0,
        };
        let base = picker.base();
        let events = picker.button.handle_command(
            base,
            &Command::Click {
                key: format!("{base}/trigger"),
            },
        );
        picker.motion.sync_picker(&picker.button, reduced);
        self.import_picker = Some(picker);
        self.process_picker_events(events);
    }

    pub(super) fn picker_command(&mut self, command: &Command) {
        let Some(picker) = self.import_picker.as_mut() else {
            return;
        };
        let base = picker.base();
        let events = if matches!(command, Command::Back) {
            picker.button.handle_system_back().unwrap_or_default()
        } else {
            picker.button.handle_command(base, command)
        };
        self.process_picker_events(events);
    }

    pub(super) fn picker_key(&mut self, input: &Input) -> bool {
        let Input::Key { key, .. } = input else {
            return false;
        };
        let Some(picker) = self.import_picker.as_mut() else {
            return false;
        };
        let base = picker.base();
        let events = match key {
            KeyInput::Escape => picker.button.handle_system_back(),
            _ => picker.button.handle_key(base, *key),
        };
        let Some(events) = events else { return false };
        self.process_picker_events(events);
        true
    }

    pub(super) fn poll_picker(&mut self) -> bool {
        let mut changed = false;
        while let Some(picker) = self.import_picker.as_mut() {
            let Ok(reply) = picker.receiver.try_recv() else {
                break;
            };
            picker.pending -= 1;
            let events = picker.button.apply_reply(reply);
            self.process_picker_events(events);
            changed = true;
        }
        changed
    }

    fn process_picker_events(&mut self, events: Vec<FilePickerEvent>) {
        for event in events {
            let Some(picker) = self.import_picker.as_mut() else {
                return;
            };
            match event {
                FilePickerEvent::Request(work) => {
                    let sender = picker.sender.clone();
                    let spawn = thread::Builder::new()
                        .name("runtime-import-browser".into())
                        .spawn(move || {
                            let reply = work.execute(&mut IoAppFileBrowserPlatform);
                            // Leaving the picker drops its private receiver and any stale replies.
                            let _ = sender.send(reply);
                        });
                    match spawn {
                        Ok(_) => picker.pending += 1,
                        Err(error) => {
                            self.input_error =
                                Some(format!("读取组件目录失败，无法启动文件浏览线程。{error}"));
                            self.import_picker = None;
                        }
                    }
                }
                FilePickerEvent::Cancelled => self.import_picker = None,
                FilePickerEvent::Selected(entry) => {
                    let picker = self.import_picker.take().expect("active import picker");
                    let id = picker.component_id;
                    let descriptor = component(id).expect("catalogued component");
                    let path = PathBuf::from(entry.path);
                    let reduced = picker.reduce_motion;
                    let motion = picker.dialog_motion;
                    match picker.step {
                        PickStep::Manifest => {
                            self.pick_file(descriptor, PickStep::Artifact(path), reduced, motion)
                        }
                        PickStep::Artifact(manifest) => {
                            self.schedule(
                                id,
                                Transfer::Local {
                                    manifest,
                                    artifact: path,
                                },
                                TaskPhase::Queued,
                            );
                        }
                        PickStep::Model(mut inputs) => {
                            inputs.push(path);
                            if id == "rife" && inputs.len() < 2 {
                                self.pick_file(
                                    descriptor,
                                    PickStep::Model(inputs),
                                    reduced,
                                    motion,
                                );
                            } else {
                                self.model_output =
                                    Some(ModelOutput::new(descriptor, inputs, reduced, motion));
                            }
                        }
                    }
                    return;
                }
                FilePickerEvent::Host(_) => {}
            }
        }
    }
}
