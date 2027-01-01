# Direct connections on a local network

An Android phone and a Mac on the same local network can move an open
conversation's session from the relay to a direct connection. Both stay
connected to the relay so the session can return to it. "Today" means
the behaviour over the relay alone.

Words used here:

- A **session** is the end to end encrypted connection between a phone and a
  Mac it opened, as in [Projects on other machines](remote.md). It carries
  **records** inside sealed **frames**, numbered from 1 in each direction.
- A **control** is a small sealed frame with a count of its own: a **receipt**
  (everything up to N has arrived), a **request** (N is missing) or a
  **check** (N was the last one sent).
- A frame is **submitted** when it is handed to a connection's writer, and
  **confirmed** when a receipt covers it.
- A **link** is one TCP connection between the two devices. A **path** is the
  relay or the link.

## The first version

One Android phone, one Mac running the desktop app, one session.

- The phone is unlocked and in front with a conversation on that Mac open.
- It is the phone's regular session to that Mac. Watches, checks, updates, its
  other computers and the daemon without a window stay on the relay.
- A phone and a Mac have one link each at most, used by one session in both
  directions. Each end names one address, and an attempt is one dial.
- Both ends keep their relay connection or a renewal in progress.
- The session joins and leaves the link at a **confirmed cut**, a point where
  everything submitted has been confirmed. Only a failed link is left in any
  other way.

When a link fails, the session falls back to the relay. Tests and diagnostic
records distinguish a **seamless** return (every line once and in order,
in the same session), a **pause**
(the same, with output standing still for a moment) and an **interruption**
(the session ends, is opened again and catches up from its last position or a
snapshot). During a relay renewal both paths can go quiet together. The
session can resume on the first usable path within the
[limits on silence](#limits-on-sending-without-an-answer).

## Finding each other

The devices use the session itself, and announce nothing on the network.

1. Both greetings list `directPath` and `frameRepair`. Only a desktop app on a
   Mac lists `directPath` as the opened side.
2. When the person opens that Mac's content, the phone checks its network
   on a separate thread while the session continues over the relay. On an
   eligible network the phone sends an **ask** with a new 16-byte ask id
   and its address. Cancelling an attempt discards any outstanding result.
3. The Mac picks its own address as described below. If none fits it does not
   answer, and no port is opened. Otherwise it listens and sends an **offer**:
   the ask id, a 16-byte link id, a 32-byte secret, the listener's public key,
   its address and port, and how many seconds the offer lasts.
4. The phone checks the address and dials once. On Android the same
   background thread reads the network again before binding the socket
   or requesting permission. A dial can wait for that read while the
   relay continues serving the session. When a call to Android has held
   that thread for a minute, a new attempt can replace it. Only one
   unanswered thread may remain behind the active one.

### Which address

Each end judges by its own network interfaces. No prefix length is sent.

- **The phone** uses its default Wi-Fi or Ethernet network. Android must
  report it as trusted, unrestricted and validated, with no captive portal,
  VPN or mobile transport. It needs exactly one private IPv4 address. The
  phone checks the network again before binding the socket to its handle
  and that address.
- **The Mac** looks up in its routing table which interface reaches the
  phone's address, without opening a socket towards it. That interface must
  not be a tunnel or point to point, and must have a private IPv4 address in
  one subnet with the phone's. A Mac with both cable and Wi-Fi gets one
  answer this way. The listener is bound to that address and interface.
  The Mac checks for network changes and checks the address and route
  again before listening and every second while the socket is open.

Both ends accept only a literal address in `10/8`, `172.16/12` or
`192.168/16`, inside their own subnet, with a prefix length from 16 to 30.
They refuse their own address and the subnet's network and broadcast
addresses, and the phone a port below 1024. An end that cannot bind as
described makes no attempt.

The same rules apply on guest Wi-Fi. When the addresses qualify, the
devices can try a direct connection. On a network that isolates clients,
the phone cannot reach the Mac and the session stays on the relay.

A match does not prove that the two are in the same place, since many homes
use the same range. An unrelated device then gets the start of a TLS handshake
that names nothing, which fails on the key before the secret is sent.

### An attempt has an identity and an end

Each end holds at most one attempt, which ends after 15 seconds. The Mac's is
bound to the account, both devices, the session, the ask id, the link id, the
listener's key, and two numbers: one changes with its network, the other with
who is allowed. The phone's has the ask id and the same two numbers.

- An offer whose ask id is not the current one is ignored.
- A new ask from the same phone replaces the Mac's attempt or link. While
  another phone has an attempt or a link, an ask is not answered. Replacing
  an attempt leaves the Mac's limit of one ask in ten seconds in force.
- Leaving a conversation cancels even an unanswered ask. The phone keeps
  one pending ask for the open conversation. Leaving the conversation
  list on screen schedules nothing.
- Going to the background, a network change, the session's end, a change in
  who is allowed, and the deadline each cancel the attempt. The attempt is
  replaced first, so a dial or callback that finishes late closes its socket.
- The secret is spent in one step with the check that the attempt is current.
  If the phone sent the secret and heard nothing back, the attempt is over,
  and its offer is never used again.

Opening the Mac's content, returning to the foreground or changing networks
schedules an attempt. The phone sends the pending ask as soon as both waits
have passed, even when the conversation stays open.

- The Mac accepts one ask every 10 seconds. The phone waits that long after
  the last ask or matching offer, plus 250 ms for delivery. This applies
  even after a network change.
- A failure adds a separate wait of 10 seconds, doubling up to 10 minutes.
  Expiry alone schedules no attempt. A network change clears this wait.
  After a network change or a link that lasted 5 minutes, the next failure
  starts a wait of 10 seconds.

## The link

TCP with TLS 1.3. The Mac listens and the phone dials. A Mac may accept TCP
without the local network permission, while sending UDP needs it, so QUIC would
bring up a question on a computer that may have nobody at it.

The listener has a new port and a new raw Ed25519 public key (RFC 7250) for
each offer. There is no certificate and no server name, and the phone accepts
only the key in the offer. The ready-made settings in rustls 0.23.49 for ring
are deprecated for lacking a post-quantum key exchange, so the link puts the
same settings together from their parts. The session inside has a post-quantum
exchange of its own.

### Messages

Each message is a four-byte length, a one-byte type and a body. Integers are
big endian. The length counts the type and the body.

| Type | Body | Use |
|---|---|---|
| 1 proof | 48 bytes | Link id and secret, from the phone, first |
| 2 ready | empty | From the Mac when the secret is spent, then from the phone |
| 3 frame | up to 122,880 bytes | One whole sealed frame with its header |
| 4 ping, 5 pong | 8 bytes | A number, and the same number back |
| 6 finish | empty | "Everything I sent is confirmed, and I send no more here" |

A length of 0 or above 122,881, a wrong body size, an unknown type, or a type
out of turn closes the link. The length is checked before memory is set aside.
Neither end uses the link for frames until it has the other's ready.

A frame from the link enters the same handling as one from the relay, as sent
by that phone or Mac. It must belong to the link's session and be data, a
control or a close.

### Before the secret is shown

Someone on the same network can see that a TCP port is open on the Mac
for the few seconds an offer lasts, at most 15 seconds. Someone who can
observe the traffic can also see addresses, packet sizes and timing.
They cannot read anything in the session. Before either end sends session
frames over the link, the phone checks the Mac's key and the Mac checks
the phone's proof that it holds the secret from the encrypted offer. The
frames stay end-to-end encrypted.

A stranger can prevent the link from opening. The session then stays on
the relay. The Mac limits the work it does for an offer:

- The Mac has one listener at most, for one offer at most. It closes when the
  secret is spent, when the attempt is cancelled, and after 15 seconds.
- It accepts one ask every 10 seconds. An offer is worth 16 connections, 4 at
  a time. After the 16th the listener closes.
- A connection is closed before any TLS work unless it comes from exactly the
  address in the ask and arrived at the address in the offer.
- One deadline of 3 seconds covers everything from accept to proof, and at
  most 8 KiB are read from the socket in that time, TLS included. Writes have
  the same deadline.
- Accepting and cryptography run away from the thread that serves sessions, and
  the frame parser cannot be reached before the proof.
- Diagnostics get one line for each offer, with counts and no addresses.

### The records in the session

Ask and offer share record type 5 in frame version 1. Older readers skip
that type. The ordinary four-byte record length counts only the body, at
most 512 bytes. Integers are big endian. The body starts with version 1
and a kind, one byte each.

| Kind | Fixed fields in order |
|---|---|
| 1 ask | 16-byte ask id |
| 2 offer | 16-byte ask id, 16-byte link id, 32-byte secret, 32-byte Ed25519 public key without DER, two-byte lifetime in seconds from 1 to 15 |

Next comes a one-byte count of addresses. Each has a type byte, a length
byte counting only its value, and that value. Type 1 is TCP over IPv4,
four address bytes and a two-byte port, zero in an ask and at least 1024
in an offer. This version sends one address. A reader skips unknown address
types by length and requires exactly one type 1 address. It drops a record
with an unknown version or kind, missing or extra bytes, or invalid fields.

They go through the ordinary packing, so they never land between the parts of
a large record, where another record ends the session. They are sent only
after both greetings and taken out before records become lines for the
application, so they are never read as a session's first line. One that cannot
be read is dropped, and the session goes on.

## One owner for every numbered frame

Today frames are numbered in a batch and then wait in an outbox that several
sessions share, where a later number could overtake them on another path. When
both greetings list `directPath`, **each direction of the session has one
queue, in number order, and one sender that takes from it.**

Once the greetings establish both capabilities, the sender takes any
numbered frames still waiting for their first submission from the shared
outbox, in order. This can include the Mac's greeting. Copies held for
renewal stay in the shared outbox until the ready exchange.

On each end, the shared outbox and the negotiated sessions take turns on
the relay, starting after the last queue served and skipping empty or
blocked queues.

- A frame is waiting, submitted or confirmed. Its sealed bytes are kept from
  before it is handed to a writer until it is confirmed.
- A frame handed to a writer counts as submitted, even if the write failed or
  was cut short. Only the confirmation settles it.
- A frame sent again is the same bytes with the same number. Nothing is sealed
  twice, and keys, numbers, held frames and half-joined records are untouched
  by a change of path.
- Controls do not wait behind data, and go between whole messages.
- The sender knows its path. The receiver takes frames from both paths at any
  time, and its count delivers each number once.

Before accepting a record, the sender counts the sealed frames waiting for
their first submission. It ends the session only when that queue already
exceeds 800 frames or 16 MiB. It accepts a record at the limit in full,
including a last part waiting in a batch. The waiting space is therefore
bounded by those limits plus one record.

Once both capabilities are agreed, the sender keeps every unconfirmed
frame. It counts the next frame before submitting it and stops at 256
frames or 4,096,000 bytes on the relay, 128 frames or 1 MiB on the link.
Controls and requested frames move even when the window is full.

## Changing path

### Joining

Each direction joins by itself, once both ends are ready:

1. The sender stops submitting new frames of this session. Frames not yet
   submitted stay in the queue. Other sessions are not affected.
2. It sends a check, which the receiver answers within 50 ms. Missing frames
   are requested and sent again as usual.
3. When everything submitted is confirmed, the link becomes its path and the
   queue goes on from the next number.

If step 3 has not come within 1 second, the sender goes on over the relay and
closes the link, and the attempt has failed. Otherwise the pause is about a
round trip through the relay and 50 ms. Nothing is outstanding at a join, so
the link never starts with a gap.

### Leaving in order

Used when the app goes to the background, when the person opens another
computer, and when either end decides to stop:

1. The end that leaves stops submitting, waits until everything is confirmed,
   and sends finish. That direction is now on the relay.
2. The other end does the same, and the socket is closed.

This has 1 second in all, after which the link counts as failed. Nothing
depends on the phone being given time for it.

### Leaving a link that failed

An end leaves the link at once when:

- the socket reports an error or its end;
- the phone locks, the network or address changes, or the computer is about to sleep;
- 2 seconds pass with something submitted and no receipt that advances,
  whatever else arrives;
- one write takes 2 seconds;
- a ping has no matching pong after 2 seconds. An end that has submitted
  nothing for 15 seconds sends one. With no submissions a dead link is
  noticed within 17 seconds. Even a receipt restarts the idle timer, so
  an end that only receives data can take longer to notice.
- a new numbered frame arrives through the relay from an end that had moved to
  the link and has not sent finish. That end has left.

It then closes the socket, sends its current receipt through the relay, and
submits everything unconfirmed again, in order, before the rest of its queue.
It does not wait for the other end. An unfinished message is thrown away with
the stream. The phone also sends a probe, described below, which tells the Mac.

The replay is at most 1 MiB, or 333 units of 5,120 bytes. At today's 409,600
bytes a second that is 2.6 seconds of the relay's whole capacity, which other
sessions share.

### Missing frames after a change

- When the last numbered frame came through the relay, even as a copy,
  a receipt sent on the link also goes through the relay. The sender may
  have left before its first link frame arrived.
- A request goes on both paths while a link is up, as one sealed control with
  one number. The answer goes through the relay, ahead of the replay.
- Receipts, requests and checks share one rising count, so a newer check can
  make an older request count for nothing. The receiver asks again every
  250 ms while it holds a later frame. A gap seen only through a check gets
  at most six requests. Another check starts the six again.
- A change of path resets the number of attempts and the 50 ms pause between
  answers. It does not reset the age of the gap, what is confirmed or the send
  limit.
- The sender's checks for a lost last frame start over when a replayed frame
  is submitted, and again when the last one is. Otherwise all three could be
  spent while the frame still waits in the queue.

The receiver's limits stay: 256 early frames, 2 seconds without progress, 4
seconds for the oldest. Past them the session ends and is opened again. A gap
is never skipped.

### Renewing the relay connection

Today, when either device renews its relay connection, frames published in the
last 3 seconds are published again. A phone that leaves Wi-Fi renews its
connection and loses its link at the same moment, so the two replays meet.

Once both ready messages arrive, the session uses only its own replay,
even while one direction waits for the cut. Its data and controls leave the
3-second store and the shared queue, releasing their reservations. When
this removes queued copies, the session starts its own replay at the oldest
unconfirmed frame. The session keeps its data and controls out of the
shared store until it ends. Other sessions and handshakes keep today's
replay.

On renewal at either end, a sender on the relay starts again at the oldest
unconfirmed frame, replacing any replay or requested copy still waiting.
A sender on a working link repeats only an unconfirmed copy it sent through
the relay on request. Renewal leaves a working link alone.
Frames arriving late from the old connection are still accepted.

The phone pauses all publishing while it waits for the broker to answer a
check. That holds back only the relay, never the link or a deadline.

## Limits on sending without an answer

**Whether the other end answers.** Before the first link the Mac allows
the relay's usual 20 seconds for progress. Once both ready messages arrive
it allows 30 seconds, enough for one relay connection attempt.

Each end enforces its own deadlines. A peer with a shorter limit can still
end the session sooner. Neither end needs to know the other's limits.

The clock starts with the first unconfirmed submission on either path.
A receipt or request that confirms more, or a new numbered frame delivered
from the phone, restarts it while something is outstanding. Full confirmation
stops it. Changing paths, duplicates, presence, a broker's reply and a
pong do not restart it. At expiry both paths are emptied and the session
is detached without a close.

The Mac can lose its old connection while still getting credentials for
the next one. During its own renewal it allows up to 15 minutes of silence,
the same bound as a quiet session. Success gives outstanding frames a
fresh interval and publication budget for replay, as on the relay alone.
A failed attempt restores the original deadline. A new connection at the
phone gives the Mac no extra time or credit.

When the phone's old relay connection carries the ping after a link failure
but drops before the reply arrives, the Mac can end even an idle session
after 30 seconds without confirmation of that reply.

**What the relay is made to carry.** The Mac's 800 units count every
publication to the relay for the session in that interval: data, controls,
frames sent again and copies made at a renewal. Frames on the link count
nothing. With fewer than 24 units left the session waits and others go on.

The phone has no unit limit. For a session that has had a link, three
checks without a receipt that advances start a 10-second wait for one.
After a link failure this wait follows the same limits as the ping below.
Only advancing confirmation clears this deadline.

### Is the session still there?

A working socket does not say that the Mac still holds the session. On either
path **only a newly delivered numbered frame counts.** A frame held for a
gap counts when it is delivered in order.

- The phone probes after 15 minutes of quiet and on return to the foreground.
  The [ordinary limits](remote.md#when-the-connection-goes-away) are 10
  seconds in the queue and 10 seconds for an answer. A broker check
  blocking publication has its own deadline.
- A failed link prompts a ping straight away, reusing a foreground ping
  already in flight. Either end can still be waiting for relay credentials.
  The phone allows the quiet interval of 15 minutes for the ping and for
  missing receipts so that the ping itself cannot cut short that wait.
- The ordinary 10 seconds start when the broker answers the phone's
  foreground check, the phone renews successfully or the Mac announces a
  new connection that calls for a probe. An uninterrupted renewal
  announced by the Mac to all devices does not call for one.
  A restarted Mac may have forgotten the session, so it gets the same
  short check as on the relay alone.
- After a foreground check or a failed link only the answer to that ping
  settles it. For a queued ping the answer clock starts at first submission.
  Replays and further announcements cannot restart it. Each newly delivered
  frame restarts it since output can precede the answer.
- Until it is settled the views show the reconnecting state they have today,
  with its delay. If the session ends, they catch up by position or snapshot
  before actions are allowed.
- A command whose outcome is unknown is not sent again by Chord itself.

## Background, sleep and relay loss

- **Background:** the phone leaves the link in order. The session stays on the
  relay for three minutes, as today.
- **Return:** the phone first changes the numbers of its attempt and link, and
  only then handles events that were waiting. It closes the old link, probes
  the session and asks again. A repeated foreground check while the app
  is already in front keeps a working link.
- **Relay loss:** when either end loses its relay connection without a renewed
  one in its place, it closes the link, and today's recovery runs. The Mac
  must do this itself, since the sessions it hosts outlive its connection.
  Both ends still handle network changes, sleep, wake and foreground
  events while the relay is away.
- **During renewal** a working link can carry the session while
  credentials are pending. When both paths fail, a successful takeover on
  the same broker replays unconfirmed frames within the limits above. A
  failed takeover with the old socket gone still starts ordinary reconnect.
- **While the link is used** the relay connection keeps its subscriptions,
  pings and renewals, and presence is handled as today.

Each end handles waiting input before giving up on a gap, a link or an
answer. A deadline can pass only once the end has read all input through
that time. Before sending it checks deadlines against the current time.
Expiry and scheduled work run under constant traffic, and time is read
again after anything that blocks.

## Ending a session

**Normal end.** In a session that negotiated both capabilities, the last
line may still be in the 100 ms batch. The end that closes stops accepting new
records and flushes the batch. It allows 1 second in all for the waiting
frames to leave and for everything submitted to be confirmed. It still
handles incoming frames during this wait.

It sends any waiting receipt before the close. It seals one close and sends
the same bytes through the relay and on the link while that direction is
open. Nothing follows a finish on the link. The relay carries the final
receipt and close through its ordinary queue and keeps them in the
3-second store for renewal. When the wait runs out, the close still goes
and the sender reports an interruption. A close cannot skip a missing
number at the receiver. The link writer has two seconds in all to finish
its current write and send the final receipt and close. A forced end
cancels this work too.

When both ends close, one may receive the other's close while it still has
frames waiting or unconfirmed. It reports an interruption and sends no
close of its own. An end that was not closing treats the outcome of each
unanswered command as unknown, as it does today.

**Forced end.** Removal, signing out, hosting turned off, a change of identity
and silence discard queued session content without waiting. At a disconnect
or when a read shows a withheld removal, both ends still send any sealed
close or refusal waiting for its first send. Neither carries session content.
Both ends discard all queued replays, including copies of closes.

The 24 hours count from when the session was opened, whatever paths it used.
They are checked, with the shorter limits for greetings and updates, before an
arriving frame is handled, before a replay and before a join. The number 2^32
stays reserved for the close. A session that expires is opened again through
the relay with new keys.

## Security

The session's keys protect the content on both paths. TLS on the link hides the
frame headers.

**When authority runs out.** Both ends reread the account's device list every
five minutes, and tries can fail. Each keeps the time of the last read that was
complete and verified, with no removal withheld. **Ten minutes after it the
link may not be used:** no ask, offer or proof is accepted, and nothing more is
read from it or written to it. The clock counts sleep, which Rust's own does
on neither system: `CLOCK_BOOTTIME` on Android, `CLOCK_MONOTONIC` on macOS. The
session then returns to the relay, where the device's token is checked at each
renewal. A new link needs a good read first.

When the device list names a removal head missing from the log, both ends
immediately reread the list and log once. A head still missing means a
removal is withheld.

**When a device is removed** none of the ten minutes apply. The same goes for
removals found to be withheld, signing out, hosting turned off and a change of
identity. In this order:

1. The number that says who is allowed changes.
2. Offers, dials, listeners and writers are cancelled, and the link is closed.
3. The session's queue, the outbox, the 3-second store and its reservations
   are cleared for that device, with the exception for waiting closes and
   refusals described above.
4. The session is detached and a close is sent. The other end may see a gap
   before it.

Closing a link for this reason never starts a replay. The number is checked
again when a link is installed and before anything it delivers is handled, so
a device removed between proof and ready gets nothing. Bytes already given to
the system cannot be called back.

## Permission

**Android 17 and later** require `ACCESS_LOCAL_NETWORK`. The first valid
offer for the open conversation can bring up Android's own question while
the phone is unlocked and Chord is in front. Chord shows nothing before or
after it. A keyboard, a sheet or an agent's request puts the question off
until another conversation opens. The phone discards the offer. A grant
starts one fresh attempt, subject to the Mac's limit of one ask in ten
seconds.

Closing the question counts as declining. Chord remembers asking and
checks the grant on return and before another attempt. The only way to
ask again in Chord is through [Direct connection in Settings](reference/phone.md#direct-connection).
Earlier Android versions have neither the question nor the row.

**The Mac** asks nothing for accepting TCP. Its firewall is a separate setting
that normally lets signed apps through. If it is on and set otherwise, it may
ask, or block the dial.

After a refusal or a block everything works through the relay. There is
no mark on a session.

**iPhone, later,** adds a sentence for the system's question, which comes at
the first dial and only in front. No call tells the answer, so the phone dials
once more, with a new ask, when the app becomes active again. The system may
take back the sockets of a suspended app. The simulator has no such
permission, so this needs a real iPhone.

## What it saves

A phone in front with one visible stream costs 96,000 units an hour today, and
with a link nothing for the stream. In the background it stays at 93,840. A
unit is 5,120 bytes, counted at publishing and at delivery with a local
broker. A 3.93 MB image took 16.6 seconds in 24 KiB parts with 80 ms of delay.
A link has not been measured, and the saving for a whole account is not known.

The pace, the pause behind large uploads and the unit limit do not apply to
the link. Packing, the 100 ms batches and the frame, record and session limits
do, since any frame may have to go over the relay.

## Later

| Left out | Taken up when |
|---|---|
| iPhone | Android has held up in daily use |
| Linux, the daemon, a computer opening another | Measured traffic is worth it |
| Windows as the opened side | The port can be allowed without a firewall question on an unattended computer |
| Several sessions or phones on a link | Measurements show their traffic |
| The link in the background | Background traffic remains a large share |
| IPv6, several addresses, parallel dials | Diagnostics show attempts failing for lack of them |
| Routed subnets and VPNs | People ask for it |
| Going on without the relay | It is wanted as a feature, with its own rules for presence and authority |
| Shorter batches, larger image parts | Real use shows that they limit the link |
| Other networks, probably over UDP | The local link has proved itself |

Addresses have a type, choosing them is separate from the session, and frames
are routed by session id, so none of these changes how frames are numbered.

## Sources

- Apple, TN3179, Understanding local network privacy
- Apple, Change Firewall settings on Mac
- Android, Local network permission, and Behavior changes for apps targeting
  Android 17
- OWASP, Denial of Service Cheat Sheet
