# Phone connection investigation

The phone and desktop use a device MQTT connection and a separate sealed session between devices. The findings below concern beta.29 code and local test doubles. They do not measure the owner's phone or the production relay.

## Session endings and limits

| Event | Limit and consequence |
| --- | --- |
| Large history or message | An encoded record, including its 5-byte header, may contain at most 16,777,216 bytes before compression. A history response is one record. An 18,000,000-byte response closes the sealed session with TooLarge even when highly compressible. An 18 MB transcript file alone does not establish its parsed response size: images and discarded transcript entries affect that size. |
| Reordered or lost frames | A gap may remain for 2 seconds, with at most 256 later frames held. Exceeding either closes the session. A loaded receiver or an interrupted network can encounter this without bad Wi-Fi. |
| Receive backlog | MQTT holds at most 800 frames and 4,096,000 bytes for its consumer, then drops incoming frames. Those drops can become fatal gaps. The bound protects memory. |
| Reconnect replay | Sent frames are retained for 3 seconds, at most 800 frames and 4,096,000 bytes. A longer interruption can leave an unrecoverable gap. |
| Publishing | The shared connection is paced at 409,600 bytes and 80 publishes per second. A large uncompressible reply takes substantial time to deliver. Compression changes transfer size, not the record limit. |
| Session age or frame counter | 24 hours or 2^32 frames ends the session. These limits are unchanged. |
| Opening | An accept must arrive within 10 seconds. CPU starvation can exceed that deadline. |
| Reconnected peer probe | Once the probe leaves the queue, any valid frame must arrive within 10 seconds. This is separate from MQTT keepalive. |
| MQTT keepalive | Requested interval is 60 seconds. The MQTT driver runs on its own thread, independently of transcript parsing and the sealed-session runner. A missing PINGRESP fails the next ping attempt. The broker may negotiate another interval. Whole-process starvation, suspension and lost networks can still prevent progress. No history-specific keepalive starvation was established. |
| Background | Native following deliberately closes after 30 seconds in the background. Coming back before that keeps the connections. Coming back later starts following anew. Android can suspend or kill the process; there is no foreground service keeping it awake through doze. |
| Lock | Page retries pause while locked. Native lifecycle and lock handling remain unchanged; unlocking is still required. |
| Account credentials | Connecting requires at least 10 minutes of access-token validity, and renewal reconnects 2 minutes before expiry. The server supplies token lifetimes. No lifetime or verification check was changed. There is no separate per-history ticket in this path. |
| Relay policy, removal, sleep | Broker disconnects, device removal, account refusal, desktop shutdown and desktop sleep can terminate connections or sessions. The broker's production maximum connection age is not established by this repository or the local double. |

## Recovery

MQTT reconnection waits start at 0.5–1 second and double to 30–60 seconds with jitter. Establishing a connection can take up to 30 seconds. Per-machine opening retries also grow to 60 seconds. Protocol calls normally time out after 60 seconds. History retries have a further 1, 2, 4, 8, 16, 32, 60 second schedule. These are separate waits, not a bound on total recovery time. Successful connection and conversation display also require discovery, handshake, hello, session listing, snapshot and history transfer.

An inactive conversation pauses its history timer and tries immediately when visible, unlocked and connected again. Its next failure now starts a fresh one-second delay. Previously that immediate attempt could fail and leave the next retry a minute away. Opening against an already unavailable machine now waits without issuing a doomed follow call. A first read interrupted by disconnection also waits and continues when the connection returns.

Native network reporting compares only online/offline and metered/unmetered state. A default-network replacement with the same two properties can be missed. Network changes that are recognized reconnect immediately and retry machines. A short background stay retains the old socket and foreground does not explicitly refresh it; a stale socket can await keepalive detection. These remain open native recovery issues. Fixing network identity needs a tested Android-to-Rust notification change. Device lifecycle verification needs a real device or the separate device tier; no emulator was started here.

## Safe changes and remaining work

Oversized successful protocol replies now become a small error identifying the 16 MiB limit and preserving the request id. The desktop uses this bridge before sending a reply through the session. Other sessions and subsequent requests can continue; oversized requests and events retain their existing handling. Conversation contents are not stored on the phone.

The large-history regression exercises both sealed directions and a localhost MQTT broker double with an 18,000,000-byte history response, then sends another request on the same session. Boundary coverage leaves a reply exactly at the record limit unchanged. Phone unit tests cover delayed retries, resumed retries, opening while disconnected and disconnection during the first read. A Chromium test checks waiting text visibility and automatic display of the conversation when its machine returns.

A large history still cannot be displayed in full over this protocol. A bounded history response using the existing cut flag would need an explicit truncation policy; full retrieval needs pagination or streaming, with a compatible protocol design. Raising the record limit, weakening verification or extending credentials is not part of this fix. The 2-second gap and backlog behavior under sustained CPU starvation need further controlled broker fault tests before changing their policy. Production connection-age policy and exact recovery latency on Android remain unmeasured.

## Verification

The new retry and first-read unit regressions failed before their fixes. The oversized-reply bridge regression also failed before the reply guard. Final checks passed: 92 phone store/component tests, all 63 conversation browser tests, desktop and phone type checks, workspace formatting, link Clippy with warnings denied, and the complete link crate suite (633 passed, one ignored, plus doc tests). The link suite's network doubles require localhost socket permission. No native phone Rust crate changed. No emulator, production account, production relay, real Chord data or real WebKit data was used. The real-app driver tier was not run on this macOS host.
