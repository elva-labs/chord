//! One pull acknowledges the preceding picture. While the writer is busy,
//! a capture replaces the waiting picture without entering the hub queue.
use crate::{caller, hub::ClientId, Core};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, Condvar, Mutex, OnceLock},
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pull {
    token: String,
    id: String,
    visit: u64,
    width: u16,
    height: u16,
    #[serde(default)]
    dy: i32,
    #[serde(default)]
    stop: bool,
    #[serde(default)]
    direct: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    pub width: u16,
    pub height: u16,
    pub direct: bool,
}

#[derive(PartialEq, Eq)]
pub struct Picture {
    pub jpeg: Vec<u8>,
    pub top: i32,
    pub tall: bool,
}
#[derive(Clone, Copy)]
pub enum End {
    Closed,
    Stalled,
}
pub type Capture = Box<dyn FnMut(i32) -> Result<Picture, End> + Send>;
type Open = dyn Fn(&str, Viewport) -> Result<Capture, End> + Send + Sync;

#[derive(Default, Clone)]
pub(crate) struct Streams {
    open: Arc<OnceLock<Arc<Open>>>,
    budget: Arc<RelayBudget>,
    workers: Arc<Mutex<Vec<std::sync::Weak<Slot>>>>,
    clients: Arc<Mutex<HashMap<ClientId, Watch>>>,
}

impl Core {
    pub fn browser_source(
        &self,
        open: impl Fn(&str, Viewport) -> Result<Capture, End> + Send + Sync + 'static,
    ) {
        let _ = self.streams.open.set(Arc::new(open));
    }
}

struct Watch {
    visit: u64,
    source: String,
    viewport: Viewport,
    slot: Arc<Slot>,
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.slot.stop();
    }
}

#[derive(Default)]
struct Slot {
    budget: Arc<RelayBudget>,
    state: Mutex<State>,
    wake: Condvar,
}
struct State {
    wanted: Instant,
    dy: i32,
    done: Option<End>,
    latest: Option<Picture>,
    sent: Option<Instant>,
    busy: bool,
}
impl Default for State {
    fn default() -> Self {
        Self {
            wanted: Instant::now(),
            dy: 0,
            done: None,
            latest: None,
            sent: None,
            busy: false,
        }
    }
}
#[derive(Default)]
struct RelayBudget(Mutex<Option<Instant>>);
impl RelayBudget {
    fn take(&self, now: Instant) -> bool {
        let mut last = self.0.lock().unwrap();
        if last.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(1)) {
            return false;
        }
        *last = Some(now);
        true
    }
}

impl Slot {
    fn offer(&self, picture: Picture, last: &mut Option<(String, i32, bool)>) -> bool {
        let signature = (
            crate::presentations::digest(&picture.jpeg),
            picture.top,
            picture.tall,
        );
        let changed = last.as_ref() != Some(&signature);
        let mut s = self.state.lock().unwrap();
        if changed && s.done.is_none() {
            *last = Some(signature);
            s.latest = Some(picture);
            self.wake.notify_all();
        }
        changed
    }

    fn stop(&self) {
        let mut state = self.state.lock().unwrap();
        state.done = Some(End::Closed);
        state.latest = None;
        self.wake.notify_all();
    }
    fn run(&self, open: &Open, source: &str, viewport: Viewport) -> Result<(), End> {
        if self.state.lock().unwrap().done.is_some() {
            return Err(End::Closed);
        }
        let mut capture = open(source, viewport)?;
        let mut last = None;
        loop {
            let dy = {
                let mut s = self.state.lock().unwrap();
                if let Some(end) = s.done {
                    return Err(end);
                }
                if s.wanted.elapsed() > Duration::from_secs(4) {
                    return Err(End::Stalled);
                }
                std::mem::take(&mut s.dy)
            };
            let picture = capture(dy)?;
            let limit = if viewport.direct {
                512 * 1024
            } else {
                180 * 1024
            };
            if picture.jpeg.len() > limit {
                return Err(End::Stalled);
            }
            let changed = self.offer(picture, &mut last);
            let s = self.state.lock().unwrap();
            let delay = if !viewport.direct {
                200
            } else if changed {
                4
            } else {
                95
            };
            drop(
                self.wake
                    .wait_timeout_while(s, Duration::from_millis(delay), |s| {
                        s.done.is_none() && s.dy == 0
                    })
                    .unwrap(),
            );
        }
    }

    fn pull(&self, dy: i32, direct: bool) -> Result<Value, String> {
        let mut s = self.state.lock().unwrap();
        if s.busy {
            return Err("A picture is already being read.".into());
        }
        s.busy = true;
        s.wanted = Instant::now();
        s.dy = (s.dy + dy.clamp(-2000, 2000)).clamp(-4000, 4000);
        if dy != 0 {
            self.wake.notify_all();
        }
        let ready = |s: &State| {
            s.latest.is_some()
                && (direct || s.sent.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)))
        };
        let (mut s, _) = self
            .wake
            .wait_timeout_while(
                s,
                Duration::from_millis(if direct { 65 } else { 225 }),
                |s| s.done.is_none() && !ready(s),
            )
            .unwrap();
        s.busy = false;
        if let Some(end) = s.done {
            return Ok(json!({"state":match end {End::Closed=>"closed",End::Stalled=>"stalled"}}));
        }
        if !ready(&s) || (!direct && !self.budget.take(Instant::now())) {
            return Ok(json!({"state":"waiting"}));
        }
        let picture = s.latest.take().unwrap();
        s.sent = Some(Instant::now());
        drop(s);
        Ok(
            json!({"state":"frame","jpeg":STANDARD.encode(picture.jpeg),"top":picture.top,"tall":picture.tall,"direct":direct}),
        )
    }
}

impl Streams {
    pub(crate) fn disconnect(&self, client: ClientId) {
        self.clients.lock().unwrap().remove(&client);
    }
    pub(crate) fn pull(&self, core: &Core, p: Pull) -> Result<Value, String> {
        let client = caller::connection().ok_or("No connection.")?;
        let source = crate::presentations::browser(core, &p.token, &p.id)?;
        let Some(open) = self.open.get().cloned() else {
            return Err("Live browser viewing is unavailable on this computer.".into());
        };
        let viewport = Viewport {
            width: p.width.clamp(240, 900),
            height: p.height.clamp(240, 1400),
            direct: p.direct,
        };
        let mut clients = self.clients.lock().unwrap();
        if p.stop {
            if clients
                .get(&client)
                .is_some_and(|w| w.visit == p.visit && w.source == source)
            {
                clients.remove(&client);
            }
            return Ok(Value::Null);
        }
        let slot = if let Some(w) = clients
            .get(&client)
            .filter(|w| w.visit == p.visit && w.source == source && w.viewport == viewport)
        {
            w.slot.clone()
        } else {
            // Include views still finishing a native callback after cancellation.
            let mut workers = self.workers.lock().unwrap();
            workers.retain(|w| w.strong_count() > 0);
            if workers.len() >= 8 {
                return Err("The browser is busy.".into());
            }

            let slot = Arc::new(Slot {
                budget: self.budget.clone(),
                ..Default::default()
            });
            workers.push(Arc::downgrade(&slot));
            clients.insert(
                client,
                Watch {
                    visit: p.visit,
                    source: source.clone(),
                    viewport,
                    slot: slot.clone(),
                },
            );
            let worker = slot.clone();
            std::thread::spawn(move || {
                if let Err(end) = worker.run(&*open, &source, viewport) {
                    let mut state = worker.state.lock().unwrap();
                    state.latest = None;
                    state.done = Some(end);
                    worker.wake.notify_all();
                }
            });
            slot
        };
        drop(clients);
        let answer = slot.pull(p.dy, p.direct)?;
        crate::presentations::browser(core, &p.token, &p.id)?;
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn picture(value: u8) -> Picture {
        Picture {
            jpeg: vec![value],
            top: i32::from(value),
            tall: true,
        }
    }
    #[test]
    fn only_the_newest_changed_picture_waits_and_stop_discards_it() {
        let slot = Slot::default();
        let mut previous = None;
        slot.offer(picture(1), &mut previous);
        slot.offer(picture(2), &mut previous);
        assert_eq!(slot.pull(0, true).unwrap()["top"], 2);
        assert!(!slot.offer(picture(2), &mut previous));
        assert!(slot.state.lock().unwrap().latest.is_none());
        slot.offer(picture(3), &mut previous);
        slot.stop();
        assert_eq!(slot.pull(0, true).unwrap()["state"], "closed");
    }

    #[test]
    fn relay_budget_is_shared_across_views() {
        let budget = RelayBudget::default();
        let now = Instant::now();
        assert!(budget.take(now));
        assert!(!budget.take(now + Duration::from_millis(999)));
        assert!(budget.take(now + Duration::from_secs(1)));
    }
}
