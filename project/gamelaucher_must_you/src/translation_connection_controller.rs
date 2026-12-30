//! One active profile test per settings page. File decoding, native OCR,
//! credential access and provider calls all stay outside the UI thread.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

use crate::{
    screen_translation::{LocalImagePreview, preview_local_image},
    screen_translation_settings::{ScreenTranslationProfile, test_connection},
    translation_secret_store::TranslationSecretStore,
};

enum ResultView {
    Connection(String),
    Image(LocalImagePreview),
}

struct TestJob {
    profile: String,
    response: Receiver<Result<ResultView, String>>,
}

#[derive(Default)]
pub struct TranslationConnectionController {
    messages: HashMap<String, String>,
    pending: Option<TestJob>,
    pub(crate) preview: Option<LocalImagePreview>,
}

impl TranslationConnectionController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start(
        &mut self,
        profile: ScreenTranslationProfile,
        secret_store: &TranslationSecretStore,
    ) {
        self.launch(profile, secret_store, None);
    }

    pub fn start_image(
        &mut self,
        profile: ScreenTranslationProfile,
        secret_store: &TranslationSecretStore,
        path: PathBuf,
    ) {
        self.launch(profile, secret_store, Some(path));
    }

    fn launch(
        &mut self,
        profile: ScreenTranslationProfile,
        store: &TranslationSecretStore,
        image: Option<PathBuf>,
    ) {
        if self.pending.is_some() {
            return;
        }
        let id = profile.id.clone();
        self.messages.remove(&id);
        let store = store.clone();
        let (sender, response) = mpsc::channel();
        let launched = thread::Builder::new()
            .name("must-you-translation-test".into())
            .spawn(move || {
                let run = || {
                    let key = if profile.provider == "luna-http" {
                        None
                    } else {
                        store.read_api_key(&profile.id)?
                    };
                    if let Some(path) = image {
                        preview_local_image(&profile, key.as_deref(), &path).map(ResultView::Image)
                    } else {
                        test_connection(&profile, key.as_deref()).map(ResultView::Connection)
                    }
                };
                // Closing the settings page discards its pending result.
                let _ = sender.send(run());
            });
        match launched {
            Ok(_) => {
                self.pending = Some(TestJob {
                    profile: id,
                    response,
                })
            }
            Err(error) => {
                self.messages.insert(id, format!("无法启动测试，{error}"));
            }
        }
    }

    pub fn leave(&mut self) {
        self.pending = None;
        self.preview = None;
    }

    pub fn poll(&mut self) -> bool {
        let Some(job) = &self.pending else {
            return false;
        };
        let reply = match job.response.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("测试意外中止，请重试。".into()),
        };
        let id = job.profile.clone();
        self.pending = None;
        match reply {
            Ok(ResultView::Image(image)) => self.preview = Some(image),
            Ok(ResultView::Connection(message)) | Err(message) => {
                self.messages.insert(id, message);
            }
        }
        true
    }

    pub fn is_busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn testing(&self) -> Option<&str> {
        self.pending.as_ref().map(|job| job.profile.as_str())
    }

    pub fn message(&self, profile_id: &str) -> Option<&str> {
        self.messages.get(profile_id).map(String::as_str)
    }

    pub fn report_picker_error(&mut self, id: String, error: String) {
        self.messages.insert(id, error);
    }
}
