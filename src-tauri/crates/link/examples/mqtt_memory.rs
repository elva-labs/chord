//! Run with cargo run -p chord-link --example mqtt_memory.
//! Counts live requested heap bytes for one idle MQTT client and driver
//! before network I/O, excluding allocator overhead and thread stacks.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use chord_link::relay::mqtt::OUTGOING_INFLIGHT;
use rumqttc::{Broker, Client, MqttOptions};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: Counting = Counting;

// SAFETY: Both operations delegate unchanged to the system allocator.
// The counter performs no allocations.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            LIVE.fetch_add(layout.size(), Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) };
    }
}

fn measure(limit: Option<u16>) -> usize {
    let before = LIVE.load(Relaxed);
    let mut mqtt = MqttOptions::new("device", Broker::tcp("localhost", 1883));
    if let Some(limit) = limit {
        mqtt.set_outgoing_inflight_upper_limit(limit);
    }
    let connection = Client::builder(mqtt).unbounded().build();
    let bytes = LIVE.load(Relaxed) - before;
    drop(connection);
    bytes
}

fn main() {
    measure(Some(OUTGOING_INFLIGHT));
    println!("Default {} bytes", measure(None));
    println!("Link {} bytes", measure(Some(OUTGOING_INFLIGHT)));
}
