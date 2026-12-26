//! Asynchronous connection-test state for screen translation profiles.

use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use crate::{
    screen_translation_settings::{ScreenTranslationProfile, test_connection},
    translation_secret_store::TranslationSecretStore,
};

pub struct TranslationConnectionController {
    messages: HashMap<String, String>,
    sender: Sender<(String, Result<String, String>)>,
    receiver: Receiver<(String, Result<String, String>)>,
    pending: usize,
}

impl TranslationConnectionController {
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            messages: HashMap::new(),
            sender,
            receiver,
            pending: 0,
        }
    }

    pub fn start(
        &mut self,
        profile: ScreenTranslationProfile,
        secret_store: &TranslationSecretStore,
    ) {
        let id = profile.id.clone();
        let api_key = if profile.provider == "luna-http" {
            Ok(None)
        } else {
            secret_store
                .read_api_key(&profile.id)
                .map(|value| value.filter(|key| !key.trim().is_empty()))
        };
        let api_key = match api_key {
            Ok(key) => key,
            Err(error) => {
                self.messages
                    .insert(id, format!("无法读取 API 密钥：{error}"));
                return;
            }
        };
        self.messages
            .insert(profile.id.clone(), "正在测试连接…".into());
        self.pending += 1;
        let sender = self.sender.clone();
        let spawn = thread::Builder::new()
            .name("must-you-translation-test".into())
            .spawn(move || {
                let result = test_connection(&profile, api_key.as_deref());
                let _ = sender.send((profile.id, result));
            });
        if spawn.is_err() {
            self.pending = self.pending.saturating_sub(1);
            self.messages
                .insert(id, "无法启动连接测试线程。".into());
        }
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        loop {
            let reply = match self.receiver.try_recv() {
                Ok(reply) => reply,
                Err(mpsc::TryRecvError::Empty)
                | Err(mpsc::TryRecvError::Disconnected) => break,
            };
            self.pending = self.pending.saturating_sub(1);
            let (id, result) = reply;
            self.messages.insert(
                id,
                match result {
                    Ok(message) => message,
                    Err(message) => format!("连接失败：{message}"),
                },
            );
            changed = true;
        }
        changed
    }

    pub fn is_busy(&self) -> bool {
        self.pending > 0
    }

    pub fn message(&self, profile_id: &str) -> Option<&str> {
        self.messages.get(profile_id).map(String::as_str)
    }
}
