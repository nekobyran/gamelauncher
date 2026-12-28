use super::*;
use crate::runtime_component_manager::import_local_component;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub(super) enum Transfer {
    Download(InstallRequest),
    Model {
        inputs: Vec<PathBuf>,
        output: Option<PathBuf>,
    },
    Local {
        manifest: PathBuf,
        artifact: PathBuf,
    },
}

impl TaskSnapshot {
    pub(super) fn label(&self) -> &'static str {
        match (&self.transfer, self.phase) {
            (Transfer::Local { .. }, TaskPhase::Downloading) => "正在导入",
            (Transfer::Local { .. }, TaskPhase::Installed) => "已导入",
            (Transfer::Local { .. }, TaskPhase::Failed) => "导入失败",
            (
                Transfer::Model {
                    output: Some(_), ..
                },
                TaskPhase::Verifying,
            ) => "正在处理文件",
            (
                Transfer::Model {
                    output: Some(_), ..
                },
                TaskPhase::Installed,
            ) => "处理完成",
            (Transfer::Model { output: None, .. }, TaskPhase::Installed) => "验证通过",
            _ => self.phase.label(),
        }
    }
}

impl RuntimeComponentsUi {
    pub(super) fn start_next(&mut self) {
        if self.active.is_some() {
            return;
        }
        while let Some(component_id) = self.queue.pop_front() {
            let Some(task) = self.tasks.get(&component_id) else {
                continue;
            };
            if !matches!(task.phase, TaskPhase::Queued | TaskPhase::Retrying) {
                continue;
            }
            let transfer = task.transfer.clone();
            let cancel = Arc::new(AtomicBool::new(false));
            let cancel_worker = Arc::clone(&cancel);
            let root = self.installs.root().to_path_buf();
            let sender = self.worker_tx.clone();
            let event_id = component_id.clone();
            let spawn = thread::Builder::new()
                .name(format!("gamelaucher-runtime-{component_id}"))
                .spawn(move || {
                    let progress = |update| {
                        let message = match update {
                            InstallProgress::Download {
                                received_bytes,
                                total_bytes,
                            } => WorkerMessage::Progress {
                                component_id: event_id.clone(),
                                received_bytes,
                                total_bytes,
                            },
                            InstallProgress::Verifying => WorkerMessage::Verifying {
                                component_id: event_id.clone(),
                            },
                        };
                        let _ = sender.send(message);
                    };
                    let result = match transfer {
                        Transfer::Download(request) => {
                            install_component(&root, &request, &cancel_worker, progress)
                                .map(|_| None)
                        }
                        Transfer::Local { manifest, artifact } => import_local_component(
                            &root,
                            &event_id,
                            &manifest,
                            &artifact,
                            &cancel_worker,
                            progress,
                        )
                        .map(|_| {
                            let mut message = "外部文件已按清单校验，平台和 ABI 匹配".to_owned();
                            if let Some(reason) = component(&event_id).and_then(|item| item.blocker)
                            {
                                message.push_str(&format!("。文件已保存，仍无法运行。{reason}"));
                            }
                            Some(message)
                        }),
                        Transfer::Model { inputs, output } => crate::local_vision::run_local_model(
                            &root,
                            &event_id,
                            &inputs,
                            output.as_deref(),
                            &cancel_worker,
                            progress,
                        )
                        .map(Some),
                    };
                    let _ = sender.send(WorkerMessage::Finished {
                        component_id: event_id,
                        result,
                    });
                });
            match spawn {
                Ok(_) => {
                    if let Some(task) = self.tasks.get_mut(&component_id) {
                        task.phase = if matches!(task.transfer, Transfer::Local { .. }) {
                            TaskPhase::Verifying
                        } else {
                            TaskPhase::Downloading
                        };
                    }
                    self.active = Some(ActiveJob {
                        component_id,
                        cancel,
                    });
                    return;
                }
                Err(error) => {
                    if let Some(task) = self.tasks.get_mut(&component_id) {
                        task.phase = TaskPhase::Failed;
                        task.error = Some(format!("无法创建运行组件处理线程：{error}"));
                    }
                }
            }
        }
    }

    pub(super) fn cancel(&mut self, component_id: &str) -> bool {
        let Some(task) = self.tasks.get_mut(component_id) else {
            return false;
        };
        if !task.phase.active() {
            return false;
        }
        task.phase = TaskPhase::Cancelled;
        self.queue.retain(|request| request != component_id);
        if let Some(active) = &self.active
            && active.component_id == component_id
        {
            active.cancel.store(true, Ordering::Release);
        }
        true
    }

    pub(super) fn transfer_busy(&self, id: &str) -> bool {
        self.tasks.get(id).is_some_and(|task| task.phase.active())
            || self
                .active
                .as_ref()
                .is_some_and(|active| active.component_id == id)
    }

    pub(super) fn schedule(&mut self, id: &str, transfer: Transfer, phase: TaskPhase) {
        self.tasks
            .insert(id.into(), TaskSnapshot::queued(transfer, phase));
        self.queue.push_back(id.into());
        self.start_next();
    }

    pub(super) fn enqueue(&mut self, id: &str, force_reinstall: bool) -> bool {
        if self.transfer_busy(id)
            || (!force_reinstall
                && self
                    .tasks
                    .get(id)
                    .is_some_and(|task| task.phase == TaskPhase::Installed))
        {
            return false;
        }
        let Some(manifest_url) = self.entered_manifest_url() else {
            return true;
        };
        let request = InstallRequest {
            component_id: id.into(),
            source: self.source,
            manifest_url,
            force_reinstall,
        };
        self.schedule(id, Transfer::Download(request), TaskPhase::Queued);
        true
    }

    pub(super) fn retry(&mut self, id: &str) -> bool {
        if self.transfer_busy(id) {
            return false;
        }
        let Some(task) = self.tasks.get(id) else {
            return false;
        };
        if !matches!(task.phase, TaskPhase::Failed | TaskPhase::Cancelled) {
            return false;
        }
        let mut transfer = task.transfer.clone();
        if let Transfer::Download(request) = &mut transfer {
            let Some(manifest_url) = self.entered_manifest_url() else {
                return true;
            };
            request.source = self.source;
            request.manifest_url = manifest_url;
        }
        self.schedule(id, transfer, TaskPhase::Retrying);
        true
    }
}
