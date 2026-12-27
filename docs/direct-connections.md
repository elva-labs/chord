# Direct connections on a local network

This is a design for issue #1167. Nothing in it is built. It describes how two devices of
one account that are on the same local network move a session's traffic from
the relay to a connection between themselves, and how they return to the
relay when that connection goes away. Statements about what Chord does today
say "today"; the rest describes what is to be built.

Words used here:

- The **host** is the machine that was opened. The **client** is the phone or
  desktop that opened it.
- A **session** is the end to end encrypted connection between them, as in
  [Projects on other machines](remote.md). It carries **records** (a line of
  JSON, terminal output) inside sealed **frames**, numbered from 1 in each
  direction.
- A **path** is a way for sealed frames to get across: the relay path, or a
  direct path over a **link**, which is one TCP connection between the two
  devices.

## What it must hold to

- The same frames, sealed with the same keys, go over either path. The
  network between two devices is trusted no more than the relay is.
- A session is opened and accepted through the relay. A link only carries
  frames of sessions that already exist.
- Every session starts on the relay, and can go back to it at any moment.
  Whatever fails about a link, the session goes on through the relay.
- Nothing is announced on the network.
- The relay is anything that publishes, subscribes and reports presence as
  the relay protocol says. Nothing here depends on who runs it.
- The person sees nothing of it, except a question their operating system
  insists on asking.

## How devices find each other

They already have a private channel, the session, so they use it. There is
no multicast DNS and no broadcast.

1. Both greetings list `directPath` among what they can do. It is only used
   when both also list `frameRepair`, which the switch depends on.
2. The client sends an **ask**: the addresses of its own network interfaces,
   each with its prefix length.
3. The host compares them with its own interfaces. If no address of the
   client is in the same subnet as one of the host's, it does nothing. It
   opens no port.
4. On a match the host starts listening on the matching addresses, and only
   those, and answers with an **offer**: the addresses and port, a 16-byte
   link id, a 32-byte secret that works once, the listener's public key, a
   transport kind and an expiry of 60 seconds.
5. The client dials.

The host remembers the last ask of each session, and makes a new offer when
its own addresses change and match. The client asks again when its network
changes and when its app returns to the foreground.

Ask, offer and leave (below) travel as a new record type in the session's
ordered stream. Today a Chord that meets a record type it does not know skips
it, and with `directPath` in both greetings such a record is never sent to
one. The relay sees sealed frames and learns nothing of the addresses.

### Which addresses count

- Loopback, point to point and tunnel interfaces are left out, so a VPN goes
  through the relay. So are the bridges of container and virtual machine
  software, where they can be recognised.
- Only addresses in the same subnet match. A home with two routed subnets
  uses the relay.
- IPv6 addresses match on the same prefix: global, unique local and link
  local. For a link local address the client adds its own interface's scope.
- The client tries the addresses in order, starting the next after 250 ms
  without waiting for the one before, and gives up on all after 2 seconds.

Two devices in different homes can both be in `192.168.1.0/24`. The client
then dials an address on its own network that is not the host. The TLS
handshake fails, because the key is not the one offered, before the client
has sent the secret. The cost is one failed dial, and on a phone possibly a
permission question that leads to nothing.

Many guest networks keep devices from reaching each other. The dial times
out and the relay stays in use. After a failed dial the client tries again
when either end's network changes, and otherwise after 10 minutes.

### Why not multicast DNS

It would work without internet access, which this does not: a session has to
be opened through the relay. Against that, it announces something on every
network the devices join, needs a list of service types or a special
entitlement on an iPhone, brings up the permission question on a Mac that
only listens, and fails on the same guest networks.

## The link

### Transport

TCP with TLS 1.3. The deciding reason is Apple's permission rule: listening
for and accepting TCP needs no local network permission, while sending any
UDP to a local address does. QUIC runs on UDP, so a Mac that is only opened
by others would show the question. A session is a single ordered stream, so
QUIC's separate streams would bring little, and its move between networks is
what the relay already provides. The TLS and async libraries needed are
already in the build. Finding the interfaces is too, and has to be shared
with the crate that holds the relay client.

The host listens and the client dials. A phone never listens.

The listener's port is chosen by the operating system each time, and its key
is a raw Ed25519 public key (RFC 7250) generated for that listener, so there
is no certificate and no name in the handshake, and the client sends no
server name. The client accepts exactly the key in the offer.

The TLS library, rustls 0.23.49, has marked its ready-made settings for the
cryptography library in use (ring) as deprecated, because they have no
post-quantum key exchange. The link should put the same settings together
from their parts, limited to TLS 1.3, which needs no other library.

The client then sends the link id and the secret inside TLS. The host
compares the secret in constant time, spends it, and answers **ready**. The
link now belongs to the device the offer was made to. There is one link for
a pair of devices, shared by all sessions between them.

After that the link carries messages of a four-byte length, a one-byte type
and a body. The types are frame, ping and pong. A frame is at most 122,880
bytes, as on the relay. A longer message, or one of another type, closes the
link.

Frames from a link enter the same handling as frames from the relay, marked
as sent by the device the link belongs to. Every check made on the sender of
a relay frame is made on them as well. Only data and close frames are taken;
opens and accepts are dropped.

### What a stranger can do to the listener

| Attempt | What happens |
|---|---|
| Scan the network | Finds a port that speaks TLS while a link is in use or offered. It names no one, and has a new key and port each time. |
| Connect without the secret | Closed after 3 seconds, or after 4 KiB, whichever is first. |
| Connect many times | At most 8 connections that have not proved themselves are held; the next is closed at once. The real client may then fail to dial and stays on the relay. |
| Connect from another subnet | Closed on accept, since the source must be in the subnet of the address it reached. |
| Pretend to be the host | Fails on the pinned key, before the secret is sent. |
| Sit between the two | Can only cut or slow the link. The session returns to the relay. |
| Watch | Sees two addresses, sizes and times. |

The listener closes when its offers have expired and 60 seconds have passed
since the last session that used it ended.

### Firewalls

Windows and some Linux distributions block incoming connections until told
otherwise. A blocked dial times out and the relay stays in use. Chord never
changes a firewall. The section on permissions says what each system does.

## Security

**Trust.** A frame is opened with the session's keys, agreed between the two
devices' own keys when the session was opened. TLS on the link adds nothing
to that trust. It keeps the frame headers, which hold a random session id, a
counter and a kind, from someone watching the network, and it keeps strangers
away from the frame parser. The TLS key exchange is not post-quantum; the
session's own is.

**Replay.** Each frame has a counter, and the receiver delivers each counter
once. It keeps one count for a direction, not one for each path, so a frame
recorded on one path and sent again on the other is dropped as already seen.
Acknowledgements and repair requests have an increasing count of their own
and are treated the same way.

**A removed device.** The client and host reread the account's device list
when the relay tells them it changed, and at least every five minutes. When a
device is no longer on it, its sessions end as they do today, and in the same
step its link is closed and its offers are withdrawn. With the relay
connected that takes about as long as it does now.

On the relay there is a second line: a removed device is refused when its
token has to be renewed. A link has no such outside check, so it has a rule
of its own: **a link closes when the device list has not been read
successfully for 10 minutes.** The price is that a home that loses its
internet loses the session 10 minutes later. The alternative is that a
removed device that can cut the internet connection keeps its access until
the session ends, up to 24 hours after it was opened.

## Switching paths

### The rule

> A receiver takes a frame from either path at any time. Each sender chooses
> the path it sends on. When it changes path it first sends every frame that
> has not been acknowledged again, in order, on the new path, and then goes
> on with its queue.

The same rule applies in both directions. The two directions switch on their
own and need not agree. Counters do the rest: a frame that arrives by both
paths is delivered once, and one that arrives early waits for those before
it.

There is one exception to a sender choosing one path: **a request for a
missing frame goes on both.** A frame can be lost on the relay just as the
receiver's own requests are going into a link that has died without anyone
noticing. The receiver ends the session when a gap stays open for 2 seconds,
which is no longer than it takes to notice the link. A request is one small
frame, sent only when something is missing, and the second copy to arrive is
dropped by its counter.

Going back to the relay does not work without sending the unacknowledged
frames again. Joining a link mostly does, but sessions then end now and then
when the relay loses frames. Sending them again costs nothing on a link, and
spares the receiver a wait for frames still on their way through the relay.

A frame sent again is the same sealed bytes with the same counter. It is
never sealed anew.

### What frame repair has to add

Today, with repair in use, a sender keeps each frame until it is
acknowledged, up to 256 frames or 4,096,000 bytes, and drops the oldest past
that. The switch needs these additions:

- **Read out what is kept,** in order, for the replay.
- **Know whether it is complete.** If a frame was dropped before it was
  acknowledged, the sender waits to switch until the acknowledgements have
  passed that frame.
- **Start the checks afresh after a replay.** A sender without an
  acknowledgement asks at most three times, 0.5 seconds apart, and today only
  a frame with a new counter starts that over. The three can all be spent on
  a dead link before it is noticed. If the last replayed frame were then lost
  on the relay, nobody would ask for it, and the end of a reply would be
  missing without a sign. Changing path must reset the checks of the sender
  and the repeated requests of the receiver.
- **Tell a request from an acknowledgement** when handing it over to be sent,
  since the first goes on both paths.
- **Keep replays out of the way of each other.** A second change of path
  during a replay drops the rest of that replay and starts again from the
  oldest unacknowledged frame.

### How much may be on its way

On a link the sender allows itself at most 128 frames or 1 MiB that are not
acknowledged, and waits when it reaches either. The replay made when joining
a link may exceed this; new frames wait until it is below. The receiver
acknowledges after 50 ms, or as soon as a quarter of the window has arrived,
whatever longer delay it uses on the relay. The replay itself must never wait
for the window: with a full window on a link that died, the acknowledgements
that would open it cannot come.

This bounds what a link that dies can cost the relay. At today's pace of 80
publishes and 409,600 bytes a second, the replay is through in about 2.6
seconds at worst. In the 5,120-byte units that today's relay is charged by,
it is at most 333.

### What a trial of the rule showed

The rule was tried with today's session and frame repair code in virtual
time. The relay took 40 to 90 ms, one frame each 13 ms in each direction,
delivered out of order and repeated 2% of frames. The link died about every
three seconds with everything on it lost, and each end noticed by itself, up
to 2.1 seconds later. Each figure is 1,000 runs of 18 seconds with about 12
changes of path. A run passes when both ends received every record once and
in order.

| Case | No loss | 2% loss | 5% loss |
|---|---|---|---|
| The rule | 1,000 | 1,000 | 1,000 |
| No link at all, for comparison | 1,000 | 1,000 | 1,000 |
| Requests only on the sender's own path | 1,000 | 980 | 964 |
| No replay on return to the relay | 427 | 400 | 321 |
| No replay on joining the link | 1,000 | 998 | 988 |
| The rule, three times the output | 1,000 | 999 | 996 |
| No link, three times the output | 1,000 | 1,000 | 999 |

Loss here is loss on the relay, after the greeting. In the runs of the rule
that did not pass, the session ended with a gap, as it can today, and would
be reopened by the usual recovery. No run of the rule ended with records
silently missing.

- **Checks.** The host stops writing as the link dies. With the checks reset,
  1,000 of 1,000 runs passed at both 2% and 10% loss. Without, 982 and 908
  did, and the others lost the end of the output without a sign.
- **Window.** A window of 256 frames instead of 128 made the longest replay
  3.4 seconds instead of 1.8. With 256, and a replay that had to wait for the
  window, 16 of 1,000 runs stopped for good.
- **Pause.** The longest a record took was 2.3 seconds with no loss and 3.0
  with 5%, against 0.2 and 1.9 with no link. Nearly all of the difference is
  the time to notice. **A link that dies without a word is therefore a pause
  of two to three seconds**, longer when output exceeds what the relay can
  carry. No line is lost, but it can be seen. When the system reports the
  network change at once, the pause should be only the replay and the relay's
  delay.

The TLS part was tried over the loopback address of one computer. A wrong key
and an ordinary TLS client without raw keys were both refused. Connecting
took 1.2 ms. A 3.93 MB image, 4.14 MB sealed, took 9 ms to seal, 2 ms to move
and 11 ms to open. Over Wi-Fi the network will decide.

Not proven by any of this:

- anything on a real network, phone, firewall or permission question
- sockets that block, close or run full in the middle of a frame
- waiting to switch until dropped frames have been acknowledged, the leave
  record, closing a session, and a change of path during the relay's own
  renewal
- the limits against strangers, and spending the secret
- the times chosen for pings, for noticing and for dialling again

### With the limit on unanswered sending

Issue #1166 proposes that a sender stop when nothing has been answered for 10
seconds, or when 800 units have been sent without an answer. That is not
built. The two fit together if it is made so:

- The 10 seconds belong to the session and run from the first unanswered
  frame. A change of path does not restart them. Noticing a dead link takes 2
  seconds and the replay up to 2.6, which leaves room for an answer.
- The units count what is published to the relay, never what goes over a
  link. The replay counts.
- An answer that arrives over a link counts as an answer.
- The relay's report that a device is gone does not stop a session whose link
  is alive.

### Noticing that a link is dead

A sender leaves the link:

- at once, on a socket error, when the operating system reports a network
  change that takes the address away, or when the computer or phone is about
  to sleep;
- after 2 seconds in which something was unacknowledged, or a ping
  unanswered, and nothing at all was received on the link.

An idle link is pinged every 15 seconds. While the app is in front, going to
use an idle link that died costs at most the 2 seconds.

The end that leaves sends a **leave** record with the link id through the
relay, after its replay, in each session that used the link. The other end
closes the link and moves its own direction. It would find out by itself, but
only when it had something to send.

After a link that was in use dies, the next dial waits 10 seconds, doubling
each time up to 10 minutes. A network change, or a link that lasted 5
minutes, starts over from 10 seconds.

Closing a session sends the close frame on both paths. It is numbered like
any other frame, so the copy that arrives second does nothing.

### Keeping the relay ready

The relay connection stays up while a link is in use, with its subscriptions,
its keep-alive pings and its token renewals, and carries nothing else for the
session. Going back needs no connection to be made. On today's relay, pings
are not charged and a renewal every 13 minutes or so costs three or four
units.

Today a client ends all its sessions when its relay connection drops, and
reopens them. With a link alive that must not happen: the session stays and
the relay connection is made again behind it. If the link dies while the
relay is also away, the session ends as it does today and the usual recovery
takes over.

Frames sent on a link are not put in the short store of recently published
frames that is sent again when the relay connection is renewed. They would
all be published for nothing.

### On a phone in the background

The link stays in use for as long as the app runs in the background. When the
system says it is about to suspend the app, the phone sends its leave. If it
gets no chance to, the host notices in 2 seconds, replays to the relay, and
the limit on unanswered sending stops it there. On return the phone treats
the old link as dead and asks again.

## Permissions

Refusing any of these leaves everything working through the relay, and Chord
does not mention it.

| System | Listening | Dialling |
|---|---|---|
| iPhone | Does not listen | Asks at the first dial |
| Android 17 and later | Does not listen | Asks when the app requests it |
| Android 16 and earlier | Does not listen | Nothing asked |
| macOS 15 and later | Nothing asked; the firewall, if on, may ask | Asks at the first dial |
| Windows | The firewall asks at the first listen | Nothing asked |
| Linux | Nothing asked; a firewall may block | Nothing asked |

**When it is asked.** At the first offer, while the app is in front. An offer
means the computer that is open has an address on this network, so the
question comes when it can be of use, and never to someone who only uses
Chord from elsewhere (apart from two homes with the same addresses, above).
Chord shows nothing of its own before it.

**iPhone.** The system shows its question when the app first dials a local
address, with a sentence the app supplies. In the background the dial is
refused and no question shown, so the phone dials only in the foreground.
There is no call that says whether permission was given. The first dial may
fail while the question is up, so the phone dials once more when the app
becomes active again. After that a refusal looks like any failed dial. The
simulator has no such permission, so this needs a real iPhone.

**Android.** The app targets SDK 37, so on Android 17 it must declare
`ACCESS_LOCAL_NETWORK` and request it. The app checks the permission before
dialling, since a dial without it typically just times out. It asks once, and
does not ask again after a refusal.

**macOS.** Accepting TCP needs no permission, so a Mac that is opened shows
nothing. A Mac that opens another asks at its first dial. Programs started
from Terminal, daemons and root are exempt; a launchd agent is not, but the
remote daemon only listens. The macOS firewall is a separate setting. It can
be set to let signed apps through by themselves.

**Windows.** When a program first listens, the firewall asks. If the person
declines, or is not an administrator, whatever they answer, Windows adds
rules that block the program, and those stay. The question would appear on a
computer that may have nobody at it. Chord installs for one user and cannot
add a rule without an administrator. So **a Windows host does not listen**,
unless a rule that allows Chord is already there. A phone opening a Windows
computer uses the relay. A Windows computer opening a Mac or Linux machine
can dial and gets a link.

**Linux.** Ubuntu's firewall is off unless turned on. Others differ, and a
blocked port means the relay.

### What the person would see

Proposals for the owner, who approves a mockup before any is built:

- One sentence in the system's question on iPhone and Mac: "Connect straight
  to your computers when they are on the same network."
- Android's own question, whose words are the system's.
- Nothing else: no setting, no mark on a session, no message about a refusal.

The connection records that Chord already keeps for diagnosis note when a
path changed and why, without addresses.

## What it saves

| | Relay today | Link |
|---|---|---|
| One visible stream of output | 144,120 units an hour, about $0.17 | None for the stream |
| A 3.93 MB image, 80 ms delay, 384 KiB parts | 10.0 s, held by the pace | About 1 s on Wi-Fi, estimated |
| The same in 24 KiB parts | 16.6 s, held by the round trips | Follows the round trip, not measured |

The relay figures were measured for issues #1166 and #1164 against a test
relay. Phones fetch 24 KiB parts one after another, so a link helps them by
its short round trip more than by its speed.

Limits that exist for the relay's sake and do not apply on a link:

- 80 publishes and 409,600 bytes a second
- the check that holds back uploads behind 64 KiB
- packing into 5,120-byte units
- the unit budget of issue #1166

The 100 ms for which small pieces of output are gathered can be shortened on
a link, to about 15 ms.

Limits that still apply, because any frame may have to go over the relay
after all, or because they protect the receiver:

- 122,880 bytes a frame and 16 MiB a record
- 2^32 frames and 24 hours a session
- the receiver's 256 early frames and its bounded queue

## Leaving the way open for other networks

- An offer names its transport kind, and its addresses have a kind. A client
  ignores kinds it does not know. QUIC with hole punching, or a relay nearer
  by, would be another kind.
- The session knows paths, not sockets. The switching rule assumes only that
  a path may lose, repeat, reorder or stop.
- Ask and offer are not tied to who opened the session, so a later version
  can let a client listen for a host that cannot.
- Matching subnets is one way to decide that a dial is worth trying, in one
  place on the host.

A path across networks will need UDP on Apple systems. TCP is the choice for
the local network and not for that.

## Building it

Each part can be reviewed by itself. Nothing is used until the greeting
offers `directPath`, which the fourth part turns on.

| Part | What | Tests |
|---|---|---|
| 1. Wire format | The record type with ask, offer and leave, in the shared wire crate, and its description in the account service's design. A release of the crate. | Fixed examples both ways; unknown kinds and long or cut input refused; an older reader skips the record. |
| 2. The switching rule | Two paths in the session: replay, window, reset checks, complete or not. No sockets. | Many seeded runs in virtual time over a relay that loses, repeats and reorders, and a link that dies midway; every record once and in order. A request while the link is dead. A lost last frame after a replay. A dropped frame delays the switch. |
| 3. The link | Interfaces and matching, listener, dial, TLS, proof, limits, ping. Not connected to sessions. | Wrong key, wrong, spent and expired secret, slow and silent strangers, the ninth connection, long messages; matching from tables of addresses. |
| 4. Joining them | Client and both kinds of host; sessions kept when the relay drops; removal; the 10 minute rule; the relay's budget. | With the fake relay: join, die, rejoin; relay away with the link alive; a removed device loses its link at once; no close or replay published for link frames. |
| 5. Two processes | A test with two real processes and the fake relay. | Cut the link in the middle of an image, in each direction; count what the relay carried. |
| 6. Android | The permission, network changes, background. | Granted, refused, taken back while in use. |
| 7. iPhone and Mac | The sentence, the first dial, suspension. | By hand, on a real iPhone and a second Mac. |
| 8. Windows, tuning, docs | The rule check on Windows; numbers from real use; the reference documents. | A Windows host with no rule never listens. |

Part 4 depends on what #1166 builds, and should come after it. Parts 1 to 3
do not.

What the owner should try on real devices, after parts 6 and 7:

1. Open a large image at home, on the phone, with the relay and with a link.
2. Walk out of Wi-Fi range while an agent is writing. The text should pause
   for a few seconds at most, and nothing should be missing or doubled.
3. Come back in range during another reply.
4. Close the lid of the computer being watched, and open it again.
5. Refuse the permission, and use Chord as usual. Allow it later in the
   system's settings.
6. Use a guest network and a VPN.
7. Leave the phone locked for ten minutes and return.
8. Remove the phone from the account on another computer while it shows an
   open session at home.

## Open questions

| Question | Recommendation |
|---|---|
| Does a link close when the device list has not been read for 10 minutes? | Yes. A removed device should not keep its access by cutting the internet connection. |
| Does a Windows host listen? | Not unless a rule already allows it. Otherwise a question appears on an unattended computer, and one wrong answer blocks Chord for good. |
| Is a pause of two to three seconds acceptable when a link dies unnoticed? | Yes, to begin with. Noticing in 1 second would halve it but leave good links on weak Wi-Fi more often. Decide after trying it on real devices. |
| Move from ring to a library with post-quantum key exchange for the link? | No. The session inside already has it, and the change would touch every platform's build. |
| Is the sentence for iPhone and Mac right? | Use it as written, after a mockup. |
| May the phone be asked on a false match between two homes? | Accept it. Later, a relay that can tell both devices they come from the same public address would remove it. |
| Should routed subnets and VPNs match? | No, for now. Being in one subnet is the only sign that needs no guessing. |

## Sources

- Apple, TN3179, Understanding local network privacy
- Android, Local network permission, and Behavior changes for apps targeting
  Android 17
- Microsoft, Windows Firewall rules
- Apple, Change Firewall settings on Mac
- Ubuntu Server, Firewalls
