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
    x: u16,
    #[serde(default)]
    y: u16,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    stop: bool,
    #[serde(default)]
    direct: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    pub width: u16,
    pub height: u16,
    pub direct: bool,
}

#[derive(PartialEq, Eq)]
pub struct Picture {
    pub details: Value,
    pub jpeg: Vec<u8>,
    pub top: i32,
    pub tall: bool,
    pub address: String,
    pub bottom: bool,
}
#[derive(Clone, Copy)]
pub enum End {
    Closed,
    Stalled,
    TooLarge,
}
#[derive(Default, Clone, Copy)]
pub struct Wheel {
    pub dy: i32,
    pub x: u16,
    pub y: u16,
}
pub type Capture = Box<dyn FnMut(Wheel) -> Result<Picture, End> + Send>;
type Open = dyn Fn(&str, &str, Viewport) -> Result<Capture, End> + Send + Sync;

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
        open: impl Fn(&str, &str, Viewport) -> Result<Capture, End> + Send + Sync + 'static,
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
    wheel: Wheel,
    remainder: Option<String>,
    done: Option<End>,
    latest: Option<Picture>,
    sent: Option<Instant>,
    busy: bool,
}
impl Default for State {
    fn default() -> Self {
        Self {
            wanted: Instant::now(),
            wheel: Wheel::default(),
            remainder: None,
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
    fn offer(&self, picture: Picture, last: &mut Option<Value>) -> bool {
        let signature = json!([
            crate::presentations::digest(&picture.jpeg),
            picture.top,
            picture.tall,
            picture.address.clone(),
            picture.bottom,
            picture.details
        ]);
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
    fn run(&self, open: &Open, source: &str, device: &str, viewport: Viewport) -> Result<(), End> {
        if self.state.lock().unwrap().done.is_some() {
            return Err(End::Closed);
        }
        let mut capture = open(source, device, viewport)?;
        let mut last = None;
        let mut idle = 0u32;
        loop {
            let dy = {
                let mut s = self.state.lock().unwrap();
                if let Some(end) = s.done {
                    return Err(end);
                }
                if s.wanted.elapsed() > Duration::from_secs(4) {
                    return Err(End::Stalled);
                }
                std::mem::take(&mut s.wheel)
            };
            let picture = capture(dy)?;
            let limit = if viewport.direct {
                512 * 1024
            } else {
                180 * 1024
            };
            if picture.jpeg.len() > limit {
                return Err(End::TooLarge);
            }
            let changed = self.offer(picture, &mut last);
            let s = self.state.lock().unwrap();
            idle = if changed || dy.dy != 0 {
                0
            } else {
                (idle + 1).min(6)
            };
            let delay = if idle == 0 {
                if viewport.direct {
                    16
                } else {
                    350
                }
            } else {
                (32u64 << idle).min(1800)
            };
            drop(
                self.wake
                    .wait_timeout_while(s, Duration::from_millis(delay), |s| {
                        s.done.is_none() && s.wheel.dy == 0
                    })
                    .unwrap(),
            );
        }
    }

    fn pull(&self, wheel: Wheel, direct: bool, offset: usize) -> Result<Value, String> {
        let mut s = self.state.lock().unwrap();
        if s.busy {
            return Err("A picture is already being read.".into());
        }
        const PART: usize = 32768;
        if offset > 0 {
            s.wanted = Instant::now();
            let Some(data) = s
                .remainder
                .as_ref()
                .filter(|data| offset < data.len() && offset.is_multiple_of(PART))
            else {
                return Ok(json!({"state":"waiting"}));
            };
            let end = (offset + PART).min(data.len());
            let more = end < data.len();
            let result = json!({"state":"part","jpeg":&data[offset..end],"more":more});
            if !more {
                s.remainder = None;
            }
            return Ok(result);
        }
        s.remainder = None;
        s.busy = true;
        s.wanted = Instant::now();
        if wheel.dy != 0 {
            s.wheel = Wheel {
                dy: (s.wheel.dy + wheel.dy.clamp(-2000, 2000)).clamp(-4000, 4000),
                ..wheel
            };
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
            return Ok(
                json!({"state":match end {End::Closed=>"closed",End::Stalled=>"stalled",End::TooLarge=>"large"}}),
            );
        }
        if !ready(&s) || (!direct && !self.budget.take(Instant::now())) {
            return Ok(json!({"state":"waiting"}));
        }
        let picture = s.latest.take().unwrap();
        s.sent = Some(Instant::now());
        let data = STANDARD.encode(picture.jpeg);
        let more = !direct && data.len() > PART;
        let jpeg = if more {
            let first = data[..PART].to_owned();
            s.remainder = Some(data);
            first
        } else {
            data
        };
        drop(s);
        Ok(
            json!({"state":"frame","jpeg":jpeg,"address":picture.address,"details":picture.details,"bottom":picture.bottom,"more":more,"top":picture.top,"tall":picture.tall,"direct":direct}),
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
        let device = caller::device().ok_or("Missing phone identity.")?;
        if source.starts_with("remote:") {
            return Ok(json!({"state":"elsewhere"}));
        }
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
        let slot = if let Some(w) = clients.get(&client).filter(|w| {
            w.visit == p.visit
                && w.source == source
                && w.viewport == viewport
                && !matches!(w.slot.state.lock().unwrap().done, Some(End::Stalled))
        }) {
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
                if let Err(end) = worker.run(&*open, &source, &device, viewport) {
                    let mut state = worker.state.lock().unwrap();
                    state.latest = None;
                    state.done = Some(end);
                    worker.wake.notify_all();
                }
            });
            slot
        };
        drop(clients);
        let answer = slot.pull(
            Wheel {
                dy: p.dy,
                x: p.x,
                y: p.y,
            },
            p.direct,
            p.offset,
        )?;
        crate::presentations::browser(core, &p.token, &p.id)?;
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn picture(value: u8) -> Picture {
        Picture {
            details: Value::Null,
            jpeg: vec![value],
            top: i32::from(value),
            tall: true,
            address: "localhost".into(),
            bottom: false,
        }
    }
    #[test]
    fn only_the_newest_changed_picture_waits_and_stop_discards_it() {
        let slot = Slot::default();
        let mut previous = None;
        slot.offer(picture(1), &mut previous);
        slot.offer(picture(2), &mut previous);
        assert_eq!(slot.pull(Wheel::default(), true, 0).unwrap()["top"], 2);
        assert!(!slot.offer(picture(2), &mut previous));
        assert!(slot.state.lock().unwrap().latest.is_none());
        slot.offer(picture(3), &mut previous);
        slot.stop();
        assert_eq!(
            slot.pull(Wheel::default(), true, 0).unwrap()["state"],
            "closed"
        );
    }

    #[test]
    fn relay_sends_only_one_part_before_other_traffic_can_run() {
        let slot = Slot::default();
        let mut frame = picture(1);
        frame.jpeg = vec![42; 100_000];
        slot.offer(frame, &mut None);
        let first = slot.pull(Wheel::default(), false, 0).unwrap();
        assert!(first["jpeg"].as_str().unwrap().len() <= 32768);
        assert_eq!(first["more"], true);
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
