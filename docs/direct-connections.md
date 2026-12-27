# Direct connections on a local network

This is a design for issue #1167. Nothing in it is built. It describes how a
phone and a Mac on the same local network move one session's traffic from the
relay to a connection between themselves, and how it returns to the relay.
"Today" means what Chord does with the send limit of issue #1166 in place.
That limit is written and not yet merged. The rest says what is to be built.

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

- The phone is in front, and the person has that Mac's content open.
- It is the phone's regular session to that Mac. Watches, checks, updates, its
  other computers and the daemon without a window stay on the relay.
- A phone and a Mac have one link each at most, used by one session in both
  directions. Each end names one address, and an attempt is one dial.
- Both ends need a working relay connection the whole time.
- The session joins and leaves the link at a **confirmed cut**, a point where
  everything submitted has been confirmed. Only a failed link is left in any
  other way.

Whatever goes wrong with a link, the session continues on the relay under the
rules it has today. Tests and diagnostic records tell three outcomes apart:
**seamless** (every line once and in order, in the same session), a **pause**
(the same, with output standing still for a moment) and an **interruption**
(the session ends, is opened again and catches up from its last position or a
snapshot). Losing the link and the relay together is an interruption.

## Finding each other

The devices use the session itself, and announce nothing on the network.

1. Both greetings list `directPath` and `frameRepair`. Only a desktop app on a
   Mac lists `directPath` as the opened side.
2. When the person opens that Mac's content, the phone sends an **ask** with a
   new 16-byte ask id and its address.
3. The Mac picks its own address as described below. If none fits it does not
   answer, and no port is opened. Otherwise it listens and sends an **offer**:
   the ask id, a 16-byte link id, a 32-byte secret, the listener's public key,
   its address and port, and how many seconds the offer lasts.
4. The phone checks the address, and dials once.

### Which address

Each end judges by its own network interfaces. No prefix length is sent.

- **The phone** uses its default network if that is Wi-Fi or Ethernet, is not
  a VPN, and has exactly one private IPv4 address. It ties the socket to that
  network and address.
- **The Mac** looks up in its routing table which interface reaches the
  phone's address, without opening a socket towards it. That interface must
  not be a tunnel or point to point, and must have a private IPv4 address in
  one subnet with the phone's. A Mac with both cable and Wi-Fi gets one
  answer this way. The listener is bound to that address and interface.

Both ends accept only a literal address in `10/8`, `172.16/12` or
`192.168/16`, inside their own subnet, with a prefix length from 16 to 30.
They refuse their own address and the subnet's network and broadcast
addresses, and the phone a port below 1024. An end that cannot bind as
described makes no attempt.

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
  another phone has the link, an ask is not answered.
- Going to the background, a network change, the session's end, a change in
  who is allowed, and the deadline each cancel the attempt. The attempt is
  replaced first, so a dial or callback that finishes late closes its socket.
- The secret is spent in one step with the check that the attempt is current.
  If the phone sent the secret and heard nothing back, the attempt is over,
  and its offer is never used again.

A new attempt is made only when the person opens the Mac's content, the app
comes to the front or the phone's network changes. It waits until 10 seconds
after a failure, doubling up to 10 minutes. A network change, or a link that
lasted 5 minutes, sets the wait back to 10 seconds.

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

A stranger can find the port, see addresses, sizes and times, and keep the
phone from getting its link, which leaves the session on the relay. These
bounds keep it from costing more:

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

Ask and offer are one new record type in the shared wire format. The body is a
version byte (1), a kind byte (1 ask, 2 offer), the fixed fields in the order
listed above, and then a count of addresses with, for each, a type byte, a
length byte and a value. Type 1 is TCP over IPv4: four address bytes and a
two-byte port, which is 0 in an ask. The seconds are two bytes. The body is at
most 512 bytes. This version sends one address, and skips types it does not
know.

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

A session that has had a link never submits a frame that would push an
unconfirmed one out of what is kept: 256 frames or 4,096,000 bytes on the
relay, 128 frames or 1 MiB on the link. The next frame is counted before it is
submitted. Controls and requested frames move even when the window is full.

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
- the network it is on changes, or the computer is about to sleep;
- 2 seconds pass with something submitted and no receipt that advances,
  whatever else arrives;
- one write takes 2 seconds;
- a ping has no matching pong after 2 seconds. An end that has submitted
  nothing for 15 seconds sends one, so an idle link that died is noticed
  within 17;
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

- A request goes on both paths while a link is up, as one sealed control with
  one number. The answer goes through the relay, ahead of the replay.
- Receipts, requests and checks share one rising count, so a newer check can
  make an older request count for nothing. While a gap is open a new request
  is therefore made every 250 ms.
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

A session that has had a link uses only its own. At the join its frames are
removed from the 3-second store, with their reservations, and later ones are
not put there. On a renewal at either end the sender starts again from the
oldest unconfirmed frame submitted to the relay, as after a failed link, and
drops copies already queued. Frames that arrive late from the old connection
are still accepted. Other sessions and handshakes keep today's replay.

The phone pauses all publishing while it waits for the broker to answer a
check. That holds back only the relay, never the link or a deadline.

## Limits on sending without an answer

**Whether the other end answers.** The Mac's 10 seconds start with the first
unconfirmed submission, on either path. A receipt or request that confirms
more, or a new numbered frame delivered from the phone, starts them again
while something is outstanding. Full confirmation stops them. A change of
path, a duplicate, presence, a broker's reply and a pong do not touch them. At
expiry both paths are emptied and the session is detached without a close.
Noticing a dead link normally leaves about 8 seconds for the replay, but after
a sleep or a delay there may be less.

**What the relay is made to carry.** The Mac's 800 units count every
publication to the relay for the session in that interval: data, controls,
frames sent again and copies made at a renewal. Frames on the link count
nothing. With fewer than 24 units left the session waits and others go on.

The phone has no such limit today. For a session that has had a link, three
checks without a receipt that advances make it uncertain. It ends if none
comes within 10 more seconds.

### Is the session still there?

A working socket does not say that the Mac still holds the session. Today any
frame that can be opened counts as life, including a late duplicate. That is
changed for all sessions: **only a newly delivered numbered frame counts.** A
frame held for a gap does not count until it is delivered.

- The phone probes with a numbered ping after a minute of quiet, as today, and
  also after returning to the front and after a failed link.
- After a return or a failed link, only the answer to that ping settles it.
- The 10 seconds for the answer start when that very frame is submitted, and
  not by a count of all publications as today. A probe not submitted within 10
  seconds also ends the session.
- Until it is settled the views show the reconnecting state they have today,
  with its delay. If the session ends, they catch up by position or snapshot
  before actions are allowed.
- A command whose outcome is unknown is not sent again by Chord itself.

## Background, sleep and relay loss

- **Background:** the phone leaves the link in order. The session stays on the
  relay for three minutes, as today.
- **Return:** the phone first changes the numbers of its attempt and link, and
  only then handles events that were waiting. It closes the old link, probes
  the session and asks again.
- **Relay loss:** when either end loses its relay connection without a renewed
  one in its place, it closes the link, and today's recovery runs. The Mac
  must do this itself, since the sessions it hosts outlive its connection.
- **While the link is used** the relay connection keeps its subscriptions,
  pings and renewals, and presence is handled as today.

Expiry and scheduled work run on time under constant traffic, and time is read
again after anything that blocks.

## Ending a session

**Normal end.** When a session that has had a link finishes, its last line may
still be in the 100 ms batch. The end that closes stops taking input, sends
the batch, waits for confirmation for at most 1 second, and then seals one
close and sends it on each path that is up. If the wait runs out the close
still goes, and the end is reported as an interruption.

**Forced end.** Removal, signing out, hosting turned off, a change of identity
and silence do not wait and do not send what is queued.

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

**When a device is removed** none of the ten minutes apply. The same goes for
removals found to be withheld, signing out, hosting turned off and a change of
identity. In this order:

1. The number that says who is allowed changes.
2. Offers, dials, listeners and writers are cancelled, and the link is closed.
3. Everything queued for that device is removed: the session's queue, the
   outbox, the 3-second store and its reservations.
4. The session is detached and a close is sent. The other end may see a gap
   before it.

Today step 3 is missing at a removal, and frames already queued still go out.
Closing a link for this reason never starts a replay. The number is checked
again when a link is installed and before anything it delivers is handled, so
a device removed between proof and ready gets nothing. Bytes already given to
the system cannot be called back.

## Permission

**Android 17 and later** require `ACCESS_LOCAL_NETWORK`, declared and granted.
The phone asks when it holds an offer and is in front, so nobody is asked who
never shares a network with their Mac, apart from homes with the same range.
Chord shows nothing of its own. The offer is dropped while the question is up,
and a yes starts one new attempt. After a no, Chord does not ask again. It
reads the permission before each ask, so allowing it later in the system's
settings works. Earlier versions ask nothing.

**The Mac** asks nothing for accepting TCP. Its firewall is a separate setting
that normally lets signed apps through. If it is on and set otherwise, it may
ask, or block the dial.

After a refusal or a block everything works through the relay, and Chord says
nothing about it. There is no setting and no mark on a session.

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

## What has been tried

A trial ran the session code in virtual time over a relay that lost, repeated
and reordered frames, and a link that died about every three seconds. It
joined without a confirmed cut and had no send limit. Each case is 1,000 runs.

- Without a replay on return 427 passed with no relay loss. With it, all did.
- At 2% loss, 18 lost the end of the output without a sign when the checks did
  not start over, and 20 ended when requests used one path only.
- A link that died silently paused output for 2 to 3 seconds.

The cut, the send limit across paths, renewal during a replay and everything on
real networks and phones are untried. The times and sizes in this document are
starting values.

## Building it

Each part is one pull request. The app offers `directPath` only from part 11,
so nothing changes for anyone before that, except by parts 4 and 5, which are
improvements by themselves.

**Can start now**

| Part | What | Tests |
|---|---|---|
| 1. Records | Ask and offer in the shared wire format, with a release of it and its description. | Fixed examples both ways. Cut, long and unknown input is refused. An older reader skips it. |
| 2. Addresses | Choosing and checking the address on each end, from given interfaces and routes. The Mac's route lookup. | Tables: cable and Wi-Fi, VPN, several matches, own, broadcast and public addresses, wide prefixes. |
| 3. Link | Listener, dial, TLS, proof, ready, messages, bounds. Not connected to a session. | Wrong key; wrong, spent and late secret; two dials at once; ready lost; slow, silent and many strangers; wrong source; largest frame; cut and blocked writes; listener gone on expiry. |

**Must wait for the send limit of #1166 to be merged**

| Part | What | Tests |
|---|---|---|
| 4. Removal and authority | Emptying all queues at a forced end. Time of the last good read, on a clock that counts sleep. | Queued output and a removal: nothing more is submitted. Failed and withheld reads do not extend the time. |
| 5. Life | Only newly delivered frames count. Probe timed from its own frame. | Duplicates and held frames after the host detached; unrelated traffic; a probe stuck in the queue. |
| 6. One queue and two paths | Queue, window, cut, replay, stall rule, and submission kept apart from relay units. No sockets. Needs 5. | Seeded runs in virtual time: a frame waiting behind a broker check at a switch; a failure before the first receipt; blocked in one direction; a request overtaken by a check; a lost last frame; the limit expiring during a replay. |
| 7. Relay renewal | One replay for a session that has had a link, in the schedulers of both ends. Needs 6. | Either end renews during a replay; the first relay copy is lost with the old connection; reservations are released; another session is undisturbed. |
| 8. Normal end | Flush, confirm, close. Expiry before handling. Needs 6. | A line in the last batch; both closes arrive; the wait runs out; input after 24 hours. |
| 9. Joining the parts | Attempts, ready, both runners, background, relay loss, leaving. Offered only in tests. Needs 1 to 8. | With the fake relay: late offers and dials, a network change during an attempt, removal between proof and ready, either relay lost. |
| 10. Two processes | A test with two real processes and the fake relay. Needs 9. | The link cut during an image each way; one process stopped without notice; relay bytes, time to the first image and longest pause counted. |
| 11. Android | Permission, network binding, front and background, and offering `directPath`. Reference docs. Needs 10 and the owner's yes. | Granted, refused, allowed later, taken back; returning with waiting events; and the owner's list below. |

In every run of parts 6 to 11 numbered lines arrive once and in order, or the
run ends in a reported interruption followed by a checked catch-up.

What the owner tries with part 11, on their Android phone and Mac: open a large
image with and without the link; walk out of Wi-Fi range while an agent is
writing, and back; close and open the Mac's lid; refuse the permission and
allow it later; use a guest network and a VPN; lock the phone for ten minutes;
remove the phone from the account while it shows an open session.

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

## For the owner

| Question | Recommendation |
|---|---|
| May Android's own question appear the first time the phone could connect directly, with nothing from Chord before it? A mockup comes before part 11. | Yes |
| Is a pause of 2 to 3 seconds acceptable when a link dies without notice, and of up to 1 second when joining? | Yes to begin with; decide again after trying part 11 |

## Sources

- Apple, TN3179, Understanding local network privacy
- Apple, Change Firewall settings on Mac
- Android, Local network permission, and Behavior changes for apps targeting
  Android 17
- OWASP, Denial of Service Cheat Sheet
