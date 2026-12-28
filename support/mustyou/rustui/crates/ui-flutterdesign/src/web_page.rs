//! FlutterDesign's `app_web_page_controller.dart` and `app_web_page.dart`.
//! The local verification checkout states `Copyright (c) 2026 nekobyran`,
//! all rights reserved. The public <https://github.com/nekobyran/flutter-design>
//! repository separately lists Apache-2.0 for its published source.
//! No networking or privileged bridge is started by constructing this module.
//! An application explicitly mounts a session and executes the returned host
//! commands with its platform's existing WebView origin and navigation policy.

mod controller;
mod model;
mod page;

pub use controller::*;
pub use model::*;
pub use page::*;

#[test]
fn web_view_slot_does_not_redirect_stale_retry() {
    let mut controller = AppWebPageController::new("https://example.com/");
    let original = AppWebView::new(&controller);
    assert_eq!(original.view("preview").key, "preview:content");
    assert_eq!(original.instance(), None);
    controller.mount();
    let instance = original.instance().expect("mounted browser slot");
    controller.open_new_tab(None, None, true).unwrap();
    let current = AppWebView::new(&controller);
    assert_ne!(current.instance(), Some(instance));
    controller.take_effects();
    assert!(!original.retry(&mut controller));
    assert!(controller.take_effects().is_empty());
}

#[test]
fn web_page_retry_keeps_current_url_and_rejects_previous_instance() {
    use ui_core::{Command, UiTree};
    let mut page = AppWebPage::new(AppWebPageController::new("https://example.com/"));
    page.controller.mount();
    let state = page.controller.active_state().unwrap();
    let session = state.borrow().session_identity().clone();
    let old = state.borrow().host_instance().unwrap();
    page.controller.take_effects();
    page.set_address_focused(true);
    page.set_address("example.com/first");
    assert!(page.submit_address());
    assert!(page.host_event(
        &session,
        old,
        AppWebViewHostEvent::Unavailable("未就绪".into())
    ));
    page.set_address_focused(true);
    page.set_address("example.com/latest");
    assert!(page.submit_address());
    page.handle_command(&Command::Click {
        key: "web-page:error-reload".into(),
    })
    .unwrap();
    let current = state.borrow().host_instance().unwrap();
    assert_ne!(current, old);
    assert!(!page.host_event(&session, old, AppWebViewHostEvent::Created));
    assert!(page.host_event(&session, current, AppWebViewHostEvent::Created));
    let effects = page.controller.take_effects();
    assert!(matches!(&effects[0], AppWebPageEffect::Host {
        command: AppWebViewHostCommand::Create { url, .. }, ..
    } if url == "https://example.com/latest"));
    assert!(!effects.iter().any(|effect| matches!(
        effect,
        AppWebPageEffect::Host {
            command: AppWebViewHostCommand::Navigate { .. },
            ..
        }
    )));
    page.set_address_focused(true);
    page.set_address("尚未提交");
    assert!(page.host_event(
        &session,
        current,
        AppWebViewHostEvent::UrlChanged("https://example.com/final".into())
    ));
    assert_eq!(page.address(), "尚未提交");
    page.set_address_focused(false);
    assert_eq!(page.address(), "https://example.com/final");
    UiTree::default().reconcile(page.view(320.0)).unwrap();
}
