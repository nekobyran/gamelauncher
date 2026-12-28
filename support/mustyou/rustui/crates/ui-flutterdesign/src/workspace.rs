//! FlutterDesign workspace contracts from the current
//! `verification/nav-motion-rebased/lib/src/package/app_detachable_session.dart`,
//! `app_tabbed_workspace.dart`, and `lib/src/shared/widgets/app_workspace_tab_bar.dart`.
//! The two package files match Apache-2.0 upstream revision
//! 9f282bf034600a51b8f2a01bbfef5c231a0c6e96. The tab bar follows the newer
//! checked-out source. Window creation, closing and guards are host requests.

mod controller;
mod model;
mod tab_bar;

pub use controller::*;
pub use model::*;
pub use tab_bar::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: &str, session: &str, source: &str) -> AppWorkspaceTab<String> {
        AppWorkspaceTab {
            identity: id.into(),
            session_identity: session.into(),
            title: id.into(),
            source_id: source.into(),
            source: format!("content:{source}"),
            has_unsaved_changes: false,
        }
    }

    fn detach_id(update: &WorkspaceUpdate<String>) -> AppWorkspaceTransferIdentity {
        match &update.commands[0] {
            WorkspaceCommand::OpenPendingHost(request) => request.transfer_identity,
            _ => panic!("expected pending host"),
        }
    }

    #[test]
    fn workspace_drag_respects_resize_pointer_and_single_release() {
        use ui_render::{Point, Rect, Size};
        let mut workspace = AppTabbedWorkspaceController::new();
        for id in ["first", "second", "third"] {
            workspace.open_tab(tab(id, id, id), true).unwrap();
        }
        let mut bar = AppWorkspaceTabBar::default();
        bar.allow_tear_off = true;
        let mut measure = |_: &str, _: f32| Size::new(28.0, 16.0);
        let narrow = bar.layout(&workspace, Rect::new(0.0, 0.0, 170.0, 40.0), &mut measure);
        bar.scroll(narrow.max_scroll, &narrow);
        let wide = bar.layout(&workspace, Rect::new(0.0, 0.0, 600.0, 40.0), &mut measure);
        let start = wide.tabs[2].rect.center();
        let id = wide.tabs[2].identity.clone();
        bar.pointer_down(1, id.clone(), start, 3);
        bar.drag_started(1);
        assert!(
            bar.pointer_up(&mut workspace, 2, start, &wide)
                .unwrap()
                .is_none()
        );
        let result = bar.pointer_up(&mut workspace, 1, start, &wide).unwrap();
        assert!(matches!(result, Some(WorkspaceTabBarOutput::Reordered(r)) if !r.changed));
        let edge = Point::new(wide.bar.x1, start.y);
        bar.pointer_down(3, id.clone(), start, 3);
        bar.drag_started(3);
        let release = |bar: &mut AppWorkspaceTabBar,
                       ws: &mut AppTabbedWorkspaceController<String>,
                       pointer| {
            bar.finish_drag(ws, pointer, edge, &wide, 0.0, Some((&id, 3)))
                .unwrap()
        };
        assert!(release(&mut bar, &mut workspace, 1).is_none());
        assert!(matches!(release(&mut bar, &mut workspace, 3),
            Some(WorkspaceTabBarOutput::TearOff(tab)) if tab == id));
        assert!(release(&mut bar, &mut workspace, 3).is_none());
    }

    #[test]
    fn workspace_ownership_acceptance() {
        let mut workspace = AppTabbedWorkspaceController::new();
        workspace
            .open_tab(tab("one", "s1", "source1"), true)
            .unwrap();
        workspace
            .open_tab(tab("two", "s2", "source2"), true)
            .unwrap();
        let receipt = workspace.reorder_tab(&"one".into(), 1).unwrap();
        assert!(receipt.changed);
        assert_eq!(
            workspace.selected_identity(),
            Some(&AppWorkspaceTabIdentity::from("two"))
        );

        let target = AppWorkspaceHostIdentity::from("window1");
        let start = workspace
            .detach_tab_to_window(
                &"two".into(),
                target.clone(),
                AppWorkspaceWindowSize {
                    width: 200.0,
                    height: 100.0,
                },
                AppWorkspaceWindowConstraints::default(),
            )
            .unwrap();
        let transfer = detach_id(&start);
        if let WorkspaceCommand::OpenPendingHost(request) = &start.commands[0] {
            assert_eq!(
                request.window_size,
                AppWorkspaceWindowSize {
                    width: 720.0,
                    height: 560.0
                }
            );
        }
        let host = AppWorkspacePendingHost {
            identity: target.clone(),
            token: Some("opaque".into()),
        };
        let attach = workspace
            .respond(WorkspaceResponse::PendingHostOpened {
                operation: transfer,
                result: Ok(host.clone()),
            })
            .unwrap();
        assert!(matches!(
            attach.commands[0],
            WorkspaceCommand::AttachPendingHost { .. }
        ));
        assert_eq!(workspace.tabs().len(), 1);
        assert!(
            !workspace
                .sessions
                .get(&"s2".into())
                .unwrap()
                .source_available()
        );
        let rollback = workspace
            .respond(WorkspaceResponse::PendingHostAttached {
                operation: transfer,
                result: Err("attach failed".into()),
            })
            .unwrap();
        assert!(matches!(
            rollback.commands[0],
            WorkspaceCommand::RollbackPendingHost { .. }
        ));
        assert_eq!(workspace.tabs().len(), 2);
        assert_eq!(
            workspace.selected_identity(),
            Some(&AppWorkspaceTabIdentity::from("two"))
        );
        let failed = workspace
            .respond(WorkspaceResponse::PendingHostRolledBack {
                operation: transfer,
                result: Err("rollback failed".into()),
            })
            .unwrap();
        assert!(matches!(
            failed.outcome,
            Some(WorkspaceOutcome::Failed(AppWorkspaceFailure {
                code: AppWorkspaceFailureCode::HostAttachFailed,
                rollback_error: Some(_),
                ..
            }))
        ));

        let transfer = detach_id(
            &workspace
                .detach_tab_to_window(
                    &"two".into(),
                    target,
                    AppWorkspaceWindowSize::default(),
                    AppWorkspaceWindowConstraints::default(),
                )
                .unwrap(),
        );
        workspace
            .respond(WorkspaceResponse::PendingHostOpened {
                operation: transfer,
                result: Ok(host.clone()),
            })
            .unwrap();
        let committed = workspace
            .respond(WorkspaceResponse::PendingHostAttached {
                operation: transfer,
                result: Ok(()),
            })
            .unwrap();
        assert!(matches!(
            committed.outcome,
            Some(WorkspaceOutcome::Detached { .. })
        ));
        let reattach = workspace
            .reattach_window(
                &"s2".into(),
                "returned".into(),
                "source3".into(),
                "returned content".into(),
                true,
            )
            .unwrap();
        let operation = match reattach.commands[0] {
            WorkspaceCommand::RequestCloseHost { operation, .. } => operation,
            _ => panic!("expected close host"),
        };
        let restored = workspace
            .respond(WorkspaceResponse::HostCloseRequested {
                operation,
                result: Ok(true),
            })
            .unwrap();
        assert!(matches!(
            restored.outcome,
            Some(WorkspaceOutcome::Reattached(_))
        ));
        assert_eq!(
            workspace.selected_tab().unwrap().session_identity,
            AppSessionIdentity::from("s2")
        );

        workspace.set_tab_unsaved(&"returned".into(), true).unwrap();
        assert_eq!(
            workspace
                .request_close_tab(&"returned".into(), AppWorkspaceCloseReason::Tab)
                .unwrap_err()
                .code,
            AppWorkspaceFailureCode::CloseVetoed
        );
        workspace.has_close_guard = true;
        let close = workspace
            .request_close_tab(&"returned".into(), AppWorkspaceCloseReason::Tab)
            .unwrap();
        let operation = match close.commands[0] {
            WorkspaceCommand::EvaluateCloseGuard { operation, .. } => operation,
            _ => panic!("expected guard"),
        };
        let closed = workspace
            .respond(WorkspaceResponse::CloseGuardEvaluated {
                operation,
                result: Ok(true),
            })
            .unwrap();
        assert!(matches!(closed.outcome, Some(WorkspaceOutcome::Closed(_))));
        assert!(matches!(
            closed.commands[0],
            WorkspaceCommand::DisposeSource { .. }
        ));
        let mut bar = AppWorkspaceTabBar::default();
        bar.allow_tear_off = true;
        let mut measure =
            |text: &str, _size: f32| ui_render::Size::new(text.len() as f64 * 7.0, 16.0);
        let layout = bar.layout(
            &workspace,
            ui_render::Rect::new(0.0, 0.0, 400.0, 40.0),
            &mut measure,
        );
        bar.pointer_down(1, "one".into(), ui_render::Point::new(30.0, 20.0), 1);
        bar.drag_started(1);
        let dragged = bar
            .pointer_up(
                &mut workspace,
                1,
                ui_render::Point::new(30.0, 70.0),
                &layout,
            )
            .unwrap();
        assert!(matches!(dragged, Some(WorkspaceTabBarOutput::TearOff(_))));
    }
}
