//! The page names the card it renders. Only the host's unseen snapshot
//! supplies the turn and request ids that a report can acknowledge.
use super::{machine::Machine, Client};
use chord_link::account_inbox::Alert;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone)]
struct View {
    device: String,
    open: Open,
    alert: Option<Alert>,
}

impl View {
    fn matches(&self, device: &str, token: &str) -> bool {
        self.device == device && self.open.token == token
    }
}

#[derive(Clone)]
struct Open {
    machine: Arc<Machine>,
    opening: u64,
    terminal: bool,
    token: String,
}

impl Open {
    fn live(&self) -> bool {
        self.machine
            .notification_opening(&self.token, self.terminal)
            == Some(self.opening)
    }

    fn close(self) {
        self.machine.report(
            self.opening,
            "sessions_held_open",
            json!({"token":self.token,"open":false}),
        );
    }

    fn seen(&self, view: &View, snapshot: &Value) {
        let turn = snapshot["turn"]
            .as_u64()
            .filter(|_| view.alert == Some(Alert::Finished));
        let requests: Vec<_> = snapshot["requests"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|pair| pair[0] == self.token)
            .filter_map(|pair| pair[1].as_str())
            .filter(|id| matches!(&view.alert, Some(Alert::Request(shown)) if shown == *id))
            .collect();
        if turn.is_some() || !requests.is_empty() {
            self.machine.report(
                self.opening,
                "sessions_held_seen",
                json!({"token":self.token,"turn":turn,"requests":requests}),
            );
        }
    }
}

#[derive(Default)]
struct State {
    unlocked: bool,
    background: bool,
    view: Option<View>,
    /// The session on screen, also while its machine is away.
    front: Option<(String, String)>,
    screen: Option<(Arc<Machine>, String)>,
    opened: Option<Open>,
    client: Option<Arc<Client>>,
    available: Option<(Instant, bool)>,
    revision: u64,
    busy: bool,
}

#[derive(Default)]
pub(crate) struct Presence(Mutex<State>);

impl Presence {
    pub fn account(self: &Arc<Self>, client: Client) {
        self.stop();
        self.0.lock().unwrap().client = Some(Arc::new(client));
    }

    pub fn stop(self: &Arc<Self>) {
        self.change(|s| {
            s.client = None;
            s.available = None;
            s.view = None;
            s.front = None;
        });
    }

    /// Whether the user looks at the session.
    #[cfg(any(test, target_os = "android"))]
    pub fn in_front(&self, device: &str, token: &str) -> bool {
        let state = self.0.lock().unwrap();
        (state.front.as_ref()).is_some_and(|(of, front)| of == device && front == token)
    }

    #[cfg(any(test, target_os = "android", target_os = "ios"))]
    pub fn visible(&self, device: &str, token: &str, alert: &Alert) -> bool {
        self.0.lock().unwrap().view.as_ref().is_some_and(|v| {
            v.matches(device, token) && v.alert.as_ref() == Some(alert) && v.open.live()
        })
    }

    pub fn foreground(self: &Arc<Self>, front: bool) {
        self.change(|s| s.background = !front);
    }

    pub fn unlocked(self: &Arc<Self>, unlocked: bool) {
        self.change(|s| s.unlocked = unlocked);
    }

    pub fn leave(self: &Arc<Self>, device: &str, token: &str) {
        self.change(|s| {
            if s.view.as_ref().is_some_and(|v| v.matches(device, token)) {
                s.view = None;
            }
            let left = |(of, front): &(String, String)| of == device && front == token;
            if s.front.as_ref().is_some_and(left) {
                s.front = None;
            }
        });
    }

    pub fn show(
        self: &Arc<Self>,
        device: &str,
        token: &str,
        machine: Option<Arc<Machine>>,
        params: &Value,
    ) {
        let open = params["open"] == true && params["active"] == true;
        if !open && params["front"] != true {
            return self.leave(device, token);
        }
        let front = Some((device.to_string(), token.to_string()));
        let screen = machine
            .clone()
            .zip(params["run"].as_str().map(str::to_owned));
        let terminal = params["terminal"] == true;
        let live = (machine.filter(|_| open))
            .and_then(|machine| Some((machine.notification_opening(token, terminal)?, machine)));
        let Some((opening, machine)) = live else {
            return self.change(|s| {
                if s.view.as_ref().is_some_and(|v| v.matches(device, token)) {
                    s.view = None;
                }
                s.front = front;
                s.screen = screen;
            });
        };
        let alert = match (params["finished"].as_bool(), &params["request"]) {
            (Some(true), Value::Null) => Some(Alert::Finished),
            (Some(false), Value::String(id)) if !terminal && !id.is_empty() => {
                Some(Alert::Request(id.clone()))
            }
            _ => None,
        };
        self.change(|s| {
            s.front = front;
            s.screen = screen;
            s.view = Some(View {
                device: device.into(),
                open: Open {
                    machine,
                    opening,
                    terminal,
                    token: token.into(),
                },
                alert,
            });
        });
    }

    // One writer orders a close after any open in flight. Local suppression
    // and lock changes take effect without waiting for either network.
    fn change(self: &Arc<Self>, update: impl FnOnce(&mut State)) {
        let mut state = self.0.lock().unwrap();
        let previous = state.screen.clone();
        update(&mut state);
        if state.background || !state.unlocked {
            state.view = None;
            state.front = None;
        }
        if state.front.is_none() {
            state.screen = None;
        }
        if let Some((old, _)) = previous {
            if state
                .screen
                .as_ref()
                .is_none_or(|(new, _)| !Arc::ptr_eq(&old, new))
            {
                old.screen(None);
            }
        }
        if let Some((machine, run)) = &state.screen {
            machine.screen(Some(run));
        }
        state.revision += 1;
        if state.busy || (state.opened.is_none() && state.view.is_none()) {
            return;
        }
        state.busy = true;
        let presence = self.clone();
        std::thread::spawn(move || presence.report());
    }

    fn available(&self) -> bool {
        let client = {
            let state = self.0.lock().unwrap();
            if let Some((until, enabled)) = state.available {
                if Instant::now() < until {
                    return enabled;
                }
            }
            state.client.clone()
        };
        let Some(client) = client else { return false };
        let answer = client.account_snapshot().and_then(|(held, api, _)| {
            api.asking_once()
                .account()
                .map(|a| a.id == *held.id() && a.notifications.is_some_and(|n| n.is_available()))
        });
        let ttl = if answer.is_ok() { 3600 } else { 60 };
        let enabled = answer.unwrap_or(false);
        let mut state = self.0.lock().unwrap();
        if !state
            .client
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &client))
        {
            return false;
        }
        state.available = Some((Instant::now() + Duration::from_secs(ttl), enabled));
        enabled
    }

    fn report(&self) {
        let mut state = self.0.lock().unwrap();
        loop {
            let revision = state.revision;
            let view = state.view.clone();
            let previous = state.opened.take();
            drop(state);
            let target = view
                .as_ref()
                .filter(|v| self.available() && v.open.live())
                .map(|v| v.open.clone());
            if let Some(old) = previous {
                if !target.as_ref().is_some_and(|new| {
                    Arc::ptr_eq(&old.machine, &new.machine)
                        && old.opening == new.opening
                        && old.token == new.token
                }) {
                    old.close();
                }
            }
            if let (Some(open), Some(view)) = (&target, &view) {
                if self.0.lock().unwrap().revision == revision {
                    let snapshot = open.machine.report(
                        open.opening,
                        "sessions_held_open",
                        json!({"token":open.token,"open":true,"snapshot":true}),
                    );
                    if let Some(snapshot) = snapshot {
                        if self.0.lock().unwrap().revision == revision {
                            open.seen(view, &snapshot);
                        }
                    }
                }
            }
            state = self.0.lock().unwrap();
            state.opened = target;
            if state.revision == revision {
                state.busy = false;
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::{
        machine::{
            tests::{hello_ok, row, until, FarEnd},
            unheard,
        },
        Sessions,
    };
    use std::sync::mpsc;

    fn host(
        support: bool,
        snapshot: impl Fn() -> Value + Send + 'static,
    ) -> (Arc<Machine>, FarEnd) {
        let (carried, far) = FarEnd::start(Box::new(move |method, far| match method {
            "hello" => {
                let mut hello = hello_ok()?;
                if support {
                    hello["can"] = json!(["notifications"]);
                }
                Ok(hello)
            }
            "sessions_held" => Ok(json!({"rows":[row("t")]})),
            "sessions_held_open" if far.params.lock().unwrap().last().unwrap()["open"] == true => {
                Ok(snapshot())
            }
            _ => Ok(Value::Null),
        }));
        let machine = Machine::open(carried, "Phone", Arc::new(|_| {}), unheard()).unwrap();
        machine.announce();
        (machine, far)
    }

    fn presence(enabled: bool) -> Arc<Presence> {
        let p = Arc::new(Presence::default());
        p.unlocked(true);
        p.0.lock().unwrap().available = Some((Instant::now() + Duration::from_secs(3600), enabled));
        p
    }

    fn settled(p: &Presence) {
        until("the reporter is idle", || !p.0.lock().unwrap().busy);
    }

    #[test]
    fn screen_follows_the_run_without_notifications_and_clears_on_lock_background_and_leave() {
        let (carried, far) = FarEnd::start(Box::new(|method, _| match method {
            "hello" => {
                let mut hello = hello_ok()?;
                hello["can"] = json!(["onScreen"]);
                Ok(hello)
            }
            "sessions_held" => Ok(json!({"rows":[row("t")]})),
            _ => Ok(Value::Null),
        }));
        let host = Machine::open(carried, "Phone", Arc::new(|_| {}), unheard()).unwrap();
        host.announce();
        let p = presence(false);
        let show = |run| {
            p.show(
                "m",
                "t",
                Some(host.clone()),
                &json!({"front":true,"run":run}),
            )
        };
        show("a");
        show("a");
        p.unlocked(false);
        show("ignored");
        p.unlocked(true);
        show("b");
        p.foreground(false);
        p.foreground(true);
        show("c");
        p.leave("m", "old");
        p.leave("m", "t");
        host.call("ping", Value::Null).unwrap();
        let reports: Vec<_> = far
            .params
            .lock()
            .unwrap()
            .iter()
            .filter_map(|p| p.get("onScreen").cloned())
            .collect();
        assert_eq!(json!(reports), json!([[], ["a"], [], ["b"], [], ["c"], []]));
    }

    #[test]
    fn only_a_visible_terminal_question_can_report_its_turn_without_a_thread() {
        let (carried, far) = FarEnd::start(Box::new(|method, _| match method {
            "hello" => {
                let mut hello = hello_ok()?;
                hello["can"] = json!(["notifications"]);
                Ok(hello)
            }
            "sessions_held" => {
                let mut ask = row("asks");
                ask["terminal"] = json!(true);
                ask["waits"] = json!("question");
                ask["waitsFor"] = json!("East or west?");
                let mut idle = row("idle");
                idle["terminal"] = json!(true);
                Ok(json!({"rows":[ask, idle, row("thread")]}))
            }
            "sessions_held_open" => Ok(json!({"turn":55, "requests":[["asks","one"]]})),
            _ => Ok(Value::Null),
        }));
        let machine = Machine::open(carried, "Phone", Arc::new(|_| {}), unheard()).unwrap();
        machine.announce();
        let p = presence(true);
        for token in ["thread", "idle", "asks"] {
            p.show(
                "m",
                token,
                Some(machine.clone()),
                &json!({"open":true, "active":true, "terminal":true, "finished":true}),
            );
            settled(&p);
            assert_eq!(p.visible("m", token, &Alert::Finished), token == "asks");
        }
        assert_eq!(
            &far.calls.lock().unwrap()[2..],
            ["sessions_held_open", "sessions_held_seen"]
        );
        assert_eq!(
            far.params.lock().unwrap()[3],
            json!({"token":"asks", "turn":55, "requests":[]})
        );
    }

    #[test]
    fn only_a_shown_request_and_finished_turn_use_the_host_snapshot() {
        let (machine, far) = host(
            true,
            || json!({"turn":55,"requests":[["t","one"],["t","two"],["other","three"]]}),
        );
        let p = presence(true);
        let show = |finished, request| {
            p.show("m","t",Some(machine.clone()), &json!({"open":true,"active":true,"finished":finished,"request":request,"token":"other","turn":100}));
            settled(&p);
        };
        show(false, Some("one"));
        assert!(p.visible("m", "t", &Alert::Request("one".into())));
        assert!(!p.visible("m", "t", &Alert::Request("two".into())));
        assert!(!p.visible("m", "t", &Alert::Finished));
        show(false, Some("three"));
        show(true, None);
        assert!(p.visible("m", "t", &Alert::Finished));
        assert!(!p.visible("other", "t", &Alert::Finished));
        p.unlocked(false);
        settled(&p);
        assert!(!p.visible("m", "t", &Alert::Finished));
        show(true, None);
        assert_eq!(
            &far.calls.lock().unwrap()[2..],
            [
                "sessions_held_open",
                "sessions_held_seen",
                "sessions_held_open",
                "sessions_held_open",
                "sessions_held_seen",
                "sessions_held_open"
            ]
        );
        let params = far.params.lock().unwrap();
        assert_eq!(
            params[3],
            json!({"token":"t","turn":null,"requests":["one"]})
        );
        assert_eq!(params[6], json!({"token":"t","turn":55,"requests":[]}));
        assert_eq!(params[7], json!({"token":"t","open":false}));
    }

    #[test]
    fn only_a_current_active_page_on_a_live_connection_can_silence_a_wake() {
        let (machine, far) = host(true, || json!({}));
        let p = presence(true);
        let show = |machine, active, finished| {
            p.show(
                "m",
                "t",
                machine,
                &json!({"open":true,"active":active,"finished":finished}),
            );
            settled(&p);
        };
        show(Some(machine.clone()), true, true);
        assert!(p.visible("m", "t", &Alert::Finished));
        assert!(!p.visible("m", "t", &Alert::Request("next".into())));
        show(Some(machine.clone()), false, true);
        assert!(!p.visible("m", "t", &Alert::Finished));
        assert_eq!(far.params.lock().unwrap().last().unwrap()["open"], false);
        show(Some(machine.clone()), true, false);
        assert!(!p.visible("m", "t", &Alert::Finished));
        show(Some(machine.clone()), true, true);
        show(None, true, true);
        assert!(!p.visible("m", "t", &Alert::Finished));
        // The user looks at the session also while its machine is away.
        assert!(p.in_front("m", "t") && !p.in_front("m", "u"));
        let looks = json!({ "open": false, "front": true });
        p.show("m", "t", Some(machine.clone()), &looks);
        assert!(p.in_front("m", "t") && !p.visible("m", "t", &Alert::Finished));
        p.foreground(false);
        assert!(!p.in_front("m", "t"));
        p.foreground(true);
        show(Some(machine.clone()), true, true);
        machine.close();
        assert!(!p.visible("m", "t", &Alert::Finished));
    }

    #[test]
    fn background_closes_an_open_conversation_and_discards_the_in_flight_snapshot() {
        let (tx, rx) = mpsc::channel();
        let (reply, wait) = mpsc::channel();
        let (machine, far) = host(true, move || {
            tx.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(10)).unwrap();
            json!({"turn":55})
        });
        let sessions = Sessions {
            presence: presence(true),
            ..Sessions::default()
        };
        let p = &sessions.presence;
        let show = || {
            p.show(
                "m",
                "t",
                Some(machine.clone()),
                &json!({"open":true,"active":true,"finished":true}),
            )
        };
        show();
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        sessions.background();
        show();
        assert!(!p.visible("m", "t", &Alert::Finished));
        reply.send(()).unwrap();
        settled(p);
        assert_eq!(
            &far.calls.lock().unwrap()[2..],
            ["sessions_held_open", "sessions_held_open"]
        );
        assert_eq!(
            far.params.lock().unwrap()[3],
            json!({"token":"t","open":false})
        );
    }

    #[test]
    fn older_host_missing_service_and_unlisted_sessions_receive_nothing() {
        for (supported, enabled, token) in [
            (false, true, "t"),
            (true, false, "t"),
            (true, true, "other"),
        ] {
            let (machine, far) = host(supported, || panic!());
            let p = presence(enabled);
            p.show(
                "m",
                token,
                Some(machine),
                &json!({"open":true,"active":true}),
            );
            settled(&p);
            p.leave("m", token);
            settled(&p);
            assert_eq!(far.calls.lock().unwrap().len(), 2);
        }
    }
}
