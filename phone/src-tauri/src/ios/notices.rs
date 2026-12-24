//! The native channel carries addresses and opaque event ids. Only the
//! unlocked page's account command can ask for a conversation.
use super::System;
use crate::{sessions::Sessions, Pairing, Phone};
use chord_link::account_crypto::wire::Id;
use chord_link::account_inbox::{maintain_for, receive, PushTarget, Registration};
use serde::{Deserialize, Serialize};
use std::sync::{mpsc, OnceLock};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Manager};

pub(super) static TARGET: OnceLock<PushTarget> = OnceLock::new();

pub fn target() -> PushTarget {
    *TARGET.get().expect("the phone has opened")
}

#[derive(Serialize)]
struct Follow {
    channel: Channel,
    account: u64,
}

#[derive(Deserialize)]
struct Report {
    account: u64,
    number: u64,
    allowed: bool,
    token: Option<String>,
    wake: Option<Id>,
    delivered: Vec<Id>,
    register: bool,
}

#[derive(Default, Serialize)]
struct Answer {
    account: u64,
    number: u64,
    show: bool,
    clear: bool,
    cancel: Vec<Id>,
    request: bool,
    refresh: Option<u64>,
}

/// Tauri retains registered channels for the life of the app. A single
/// worker orders changes across sign-out and pairing with another account.
pub struct Reports(Channel);

pub fn follow(app: &AppHandle, account: u64) {
    let channel = app.state::<Reports>().0.clone();
    let _ = app
        .state::<System>()
        .0
        .run_mobile_plugin::<()>("noticeFollow", Follow { channel, account });
}

pub fn reports(app: &AppHandle) -> Reports {
    let (send, reports) = mpsc::channel::<Report>();
    let channel = Channel::new(move |body| {
        if let InvokeResponseBody::Json(json) = body {
            if let Ok(report) = serde_json::from_str(&json) {
                let _ = send.send(report);
            }
        }
        Ok(())
    });
    let plugin = app.state::<System>().0.clone();
    let app = app.clone();
    std::thread::spawn(move || {
        for report in reports {
            let account = report.account;
            let pairing = app.state::<Pairing>();
            let result = pairing.conversation_operation(account, |held| {
                let mut answer = Answer {
                    account,
                    number: report.number,
                    ..Answer::default()
                };
                if report.register {
                    let result = maintain_for(
                        &held.client,
                        target(),
                        report.allowed,
                        || {
                            answer.request = report.token.is_none();
                            report.token
                        },
                        || app.state::<Sessions>().choices_changed(),
                    );
                    match result {
                        Ok(Registration::RefreshIn(seconds)) => answer.refresh = Some(seconds),
                        Ok(Registration::Idle) if !answer.request => answer.clear = true,
                        Err(_) => answer.refresh = Some(60),
                        _ => (),
                    }
                }
                if !answer.clear && (report.wake.is_some() || !report.delivered.is_empty()) {
                    let mut delivery = receive(&held.client, report.wake);
                    delivery.suppress_visible(|machine, token, alert| {
                        app.state::<Phone>().gate.is_open()
                            && app
                                .state::<Sessions>()
                                .presence
                                .visible(machine, token, alert)
                    });
                    answer.show = delivery.show.is_some() && !delivery.retry;
                    answer.clear = delivery.clear;
                    answer.cancel = delivery.cancel;
                    if let Some(waiting) = delivery.waiting {
                        answer.cancel.extend(
                            report
                                .delivered
                                .into_iter()
                                .filter(|id| !waiting.contains(id)),
                        );
                    }
                }
                Ok(answer)
            });
            let Ok(answer) = result else { continue };
            let _ = plugin.run_mobile_plugin::<()>("noticeAnswer", answer);
        }
    });
    Reports(channel)
}

pub fn changed(app: &AppHandle, leave: bool) {
    let _ = app
        .state::<System>()
        .0
        .run_mobile_plugin::<()>("noticeChange", serde_json::json!({"leave":leave}));
}
