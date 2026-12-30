//! Shared file picker session for one on-device image test.
use super::*;
use crate::game_launcher_layout::DESKTOP_LAYOUT;
use rustui::{
    core::KeyInput,
    flutterdesign::controls::{
        AppFileFilter, AppFilePickerButton, AppFilePickerMotion, FilePickerEvent, FilePickerReply,
        IoAppFileBrowserPlatform,
    },
};
use std::{path::PathBuf, thread};

const PICKER: &str = "screen-translation-image-picker";

pub(super) struct ImagePicker {
    pub profile: ScreenTranslationProfile,
    button: AppFilePickerButton,
    motion: AppFilePickerMotion,
    reduced: bool,
    requests: Vec<Receiver<FilePickerReply>>,
    outcome: Option<Result<Option<PathBuf>, String>>,
}

impl ImagePicker {
    pub fn new(
        profile: ScreenTranslationProfile,
        reduced: bool,
        style: AppMaterialDialogMotion,
    ) -> Self {
        let button = AppFilePickerButton {
            browse_label: "选择包含文字的图片".into(),
            filters: vec![AppFileFilter {
                label: "图片".into(),
                extensions: ["png", "jpg", "jpeg", "bmp", "webp"]
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            }],
            ..Default::default()
        };
        let mut motion = AppFilePickerMotion::new_for_presentation(DESKTOP_LAYOUT, reduced);
        motion.set_motion(style);
        let mut picker = Self {
            profile,
            button,
            motion,
            reduced,
            requests: Vec::new(),
            outcome: None,
        };
        picker.command(&Command::Click {
            key: format!("{PICKER}/trigger"),
        });
        picker.motion.sync_picker(&picker.button, reduced);
        picker
    }

    pub fn command(&mut self, command: &Command) {
        if self.outcome.is_some() {
            return;
        }
        // Retain a closing dialog only for actions that can actually pop it.
        let ending = matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key.ends_with("/cancel")
                || key.ends_with("/close") || key.ends_with("/select"));
        let old = ending.then(|| self.button.dialog.clone()).flatten();
        let events = if matches!(command, Command::Back) {
            self.button.handle_system_back().unwrap_or_default()
        } else {
            self.button.handle_command(PICKER, command)
        };
        if self.button.dialog.is_none() {
            self.button.dialog = old;
        }
        self.process(events);
    }

    pub fn key(&mut self, key: KeyInput) -> bool {
        if key == KeyInput::Escape {
            self.command(&Command::Back);
            return true;
        }
        if self.outcome.is_some() {
            return true;
        }
        let old = (key == KeyInput::Enter)
            .then(|| self.button.dialog.clone())
            .flatten();
        let Some(events) = self.button.handle_key(PICKER, key) else {
            return false;
        };
        if self.button.dialog.is_none() {
            self.button.dialog = old;
        }
        self.process(events);
        true
    }

    fn process(&mut self, events: Vec<FilePickerEvent>) {
        for event in events {
            match event {
                FilePickerEvent::Request(work) => {
                    let (send, receive) = mpsc::channel();
                    let result = thread::Builder::new()
                        .name("translation-image-picker".into())
                        .spawn(move || {
                            let reply = work.execute(&mut IoAppFileBrowserPlatform);
                            // A closed picker no longer retains its receiver.
                            let _ = send.send(reply);
                        });
                    match result {
                        Ok(_) => self.requests.push(receive),
                        Err(error) => {
                            self.outcome = Some(Err(format!("无法浏览图片目录，{error}")))
                        }
                    }
                }
                FilePickerEvent::Selected(entry) => {
                    self.outcome = Some(Ok(Some(entry.path.into())))
                }
                FilePickerEvent::Cancelled => self.outcome = Some(Ok(None)),
                FilePickerEvent::Host(_) => {}
            }
        }
        if self.outcome.is_some() {
            self.requests.clear();
            self.motion.set_visible(false, self.reduced);
        }
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let mut index = 0;
        while index < self.requests.len() {
            let events = match self.requests[index].try_recv() {
                Ok(reply) => self.button.apply_reply(reply),
                Err(TryRecvError::Empty) => {
                    index += 1;
                    continue;
                }
                Err(TryRecvError::Disconnected) => {
                    self.outcome = Some(Err("目录读取意外中止，请重新选择。".into()));
                    Vec::new()
                }
            };
            self.requests.swap_remove(index);
            self.process(events);
            changed = true;
        }
        changed
    }

    pub fn take_result(&mut self) -> Option<Result<Option<PathBuf>, String>> {
        if self.motion.route_mounted() {
            None
        } else {
            self.outcome.take()
        }
    }

    pub fn pending(&self) -> bool {
        !self.requests.is_empty() || self.outcome.is_some()
    }

    pub fn animating(&self) -> bool {
        self.motion.is_animating() || self.motion.refresh_animating()
    }

    pub fn advance(&mut self, elapsed: Duration, reduced: bool) {
        self.reduced = reduced;
        if self.outcome.is_some() {
            self.motion.set_visible(false, reduced);
        } else {
            self.motion.sync_picker(&self.button, reduced);
        }
        self.motion.advance(if reduced {
            Duration::from_millis(200)
        } else {
            elapsed
        });
    }

    pub fn mount(&self, host: View, size: Size) -> View {
        self.button
            .mount_with_motion(PICKER, host, size, DESKTOP_LAYOUT, Some(&self.motion))
    }
}
