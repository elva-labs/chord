# Chord on the phone

[Pair your phone](#install) to start sessions on a computer or server.
You can send messages and images, answer questions, approve requests
and stop a turn. The agent runs on the computer.

- [Try the demo](#try-the-demo) before pairing.
- [Find a session](#folding-projects) or [start one](#start-a-session).
- [Check delivery](#outgoing-messages) or [open a file](#presented-files).
- [Choose notifications](#phone-notifications) or [sign out](#signing-out-on-the-phone).

## Android preview

Get the APK from a [release](https://github.com/elva-labs/chord/releases).
Use an arm64 phone running Android 11 or later with a PIN, password or
pattern. Pair it with a desktop signed in to your
[Chord account](settings.md#chord-account). There is no Play Store or iOS download.

Pairing lets the phone [run commands as you](#commands-offered-by-the-agent).
Review [what the phone can access](#privacy) before sharing a device.

## Start a session

Tap **+** above the sessions list. **New session** uses the computer
selected in the list or, under **All machines**, the one with the most
recent session activity. **On** lists the account's computers. An
unavailable computer says why it cannot be chosen. A computer whose
greeting lacks `phoneStart` needs an update.

**Project** shows the projects open on that computer, most recently
used first, including projects with no sessions. A server without a
window also offers projects named by the sessions it holds or has
saved, even after a restart with no desktop connected. The folder
must still exist. Chord excludes its own folder and everything inside it,
including Chats, from both `phone_projects` and ordinary `phone_start`
requests. Below the projects you can
[make an empty folder or clone a repository](#making-projects-from-a-phone).
These choices are available even on a computer with no projects.
A computer that offers [existing folders](#opening-an-existing-folder)
can open one when you start.

**Agent** offers installed conversation agents for that project. The
computer leaves out agents it knows are signed out. When it cannot check
sign-in, the phone says so and lets you choose the agent. The last one
used there is selected when available. A single choice is already set.

Write a message and tap **Start on** followed by the computer's name.
The conversation opens with the message sent. A desktop window adds
the row and keeps its selection. A server can run the session without a
window. A refusal leaves the words in place and says why.

The phone keeps the message, computer, project and agent together in
its sealed drafts. Tap **+** to return to the draft, even after an app
restart. When a choice is no longer available, the phone says so and
waits for you to choose again. Signing out clears the draft.

Before sending, the phone saves a start id with the draft. A failed
save stops the request. After a lost reply the phone warns that the
session may already be running. Retrying unchanged uses the saved id.
Changing the message or a choice starts a separate session.

The phone asks for choices with `phone_projects`. It sends `phone_start`
over the live connection with a fresh id, project, agent and text.
The computer checks the paired device, listed project, agent, sign-in and
folder trust. For this call, settle trust and sign-in on the computer
first. The computer supplies the account, model, permission
mode, effort and compaction setting. A desktop window shares the last
Codex profile picked for the project. The computer uses it when the
account still has it, leaving the model and effort to the profile.
Opening a folder uses a separate [project call](#project-calls).
The phone cannot change the launch settings or attach pictures to
the first message.

Before launching the agent the computer records the phone, start id,
session token and time on disk. It marks the record sent when it accepts
the message. A retry returns the same token even after a restart.
When only the reservation survived, the computer says it cannot confirm
delivery and starts nothing. Check the session list before trying a
different message.

The computer keeps up to 4,096 records for 30 days. When full, it
refuses new starts until a record expires. The phone stops retrying a
saved start after 30 days. For a project job the phone counts from job
creation and stops a day early to allow for differences between clocks.

## Try the demo

Before pairing, choose **Try the demo, no computer needed** on the first
screen. The same button appears when Chord asks for a screen lock or
passcode. Without one, Chord cannot check pairing and only the demo
opens. Setting a lock ends that visit. After unlocking, a paired phone
shows its own sessions and an unpaired phone shows the pairing screen.

The demo runs offline on Android and iPhone. **Sample computer** has six
sessions across two projects, one of them leading a team. Tap **+** to start another with a prepared
reply. Under **Project** you can also make a sample folder or simulate
a clone. The demo contacts no Git server. Open the two backgrounds in **Add a dark theme**, swipe between
them and close the viewer to answer the question. You can also
allow or refuse the request in **Update the packages**, or stop the work
in **Make the start page faster**. In **Share a recipe by link** an
approval waits for you: allow another round or waive it, and the team
hands its change over. In **Fix the broken links** the agent leaves a
command to you: run it from the mark beside it and the agent goes on.
Nothing runs anywhere. Replies are prepared. No agent reads
the messages. Words and attached images stay on the phone. The demo
opens no links and asks for no permissions. Copy uses the phone’s clipboard.

The strip above each screen says **Demo**. Choose **Leave**, go back
from the sessions list or choose **Pair your computer** in Settings to
return to the first screen. Leaving discards the sample conversations,
drafts, images and list choices. Each visit starts with the same sample.
A visit started with a screen lock continues after locking and unlocking.

## Install

1. On the desktop, open Settings › Your machines and the steps under
   **A phone**, and scan the QR code there with the phone's camera. It
   downloads `Chord.Android.preview.<version>.arm64.apk` of the desktop's
   version. Where it opens the releases page instead, choose the newest release,
   expand **Assets** and download that file.
2. Open the downloaded APK. Android may ask to allow this browser or file
   manager to install unknown apps. Allow it for this installation, then
   choose **Install**. The permission can be turned off afterwards.
3. Open **Chord** and unlock it with the phone's fingerprint, face or screen
   lock. A phone without a screen lock asks for one first.
4. On the desktop, choose **Show code** in the same steps. On the phone, scan
   it or type the eight characters. Enter the six digits shown on the phone
   in [the desktop request](settings.md#adding-a-phone) and choose **Add**.
   On a desktop that displays digits instead, choose **Add** only when they
   match the phone.
5. After typing the eight characters, wait while the computer says **Adding**.
   Choose **Yes** on the phone when the computer says the phone is in your
   account, for example “Pixel 9 is in your account”. For any other message,
   choose **No** to remove the account from the phone. The question stays
   through a restart. A scan skips this question.

Android may display an additional installation check. Follow the phone's
instructions. A work or school administrator may prevent APK installation.
The APK's `.sha256` asset gives its SHA-256 checksum.

## Update

Download the APK from a newer release and open it as above. Choose **Update**
to install over Chord and keep its data. Release APKs use the same signing
key and increasing Android version codes. Android refuses an older code or
a different signing key. Do not uninstall Chord to update it: uninstalling
removes its local data and keys. Chord Dev is a separate app and uses the
development service; installing the preview does not update it.

## Account settings

Settings shows the account's saved display name and login. The main
screen's Settings button shows the account's picture, or a person in
outline when there is none. Its picture is an address supplied by the
sign-in issuer, as on the desktop. The app fetches web pictures only from
`https://avatars.githubusercontent.com`, at most 256 KiB, and hands the
page the picture's bytes. Raster data URLs can also supply a picture.
Other addresses show an initial in Settings instead. The page's content
policy permits local images, data URLs and blobs, with no web image hosts.

Settings and the main screen open with what the phone last read, without
waiting for the account service, and refresh it behind what is shown. A
failed refresh keeps what is shown and says so at the foot of Settings.
Which computers the account has is part of what is kept. Whether each is
online, asleep or away is always what the phone sees now.

Machines counts and lists computers, leaving phones out. The account's
encrypted labels supply their names; the followed machines supply online,
looking, asleep and offline status. Discovery lasts 31 seconds. An unheard
computer is offline when discovery ends. Only a computer that says it
refuses is shown as refusing. Labels are display names and do not prove a
device's identity.

The Name row renames this phone through its encrypted device label. A name
has 1 to 100 characters and no control characters. A failed rename leaves
the previous name intact and offers another attempt. The Added row shows
the registration date and the desktop that added the phone when known.
The year is shown only when the registration is from another year.

Hints, under This phone, is the [switch for hints](settings.md#notifications)
that all your devices share. It works on the phone at once, also offline,
and reaches the account when the phone does. It can be changed once the
phone has read the account's hints. The phone keeps what it has not sent
yet encrypted, and deletes it when you sign out. That its own hint was shown
stays on the phone, also after you sign out, so the hint does not come back.
That holds the hint's name and nothing of the account.

### Direct connection

When you open a Mac's conversation on your Android phone, the phone can
connect directly to the Mac over the same local network. On guest Wi-Fi
that keeps devices apart, the conversation stays on the relay.

Android 17 and later can ask to use the local network while the
conversation is open. [When Android asks](../direct-connections.md#permission)
describes the timing. Declining or dismissing the question keeps the
conversation on the relay.

**Settings** shows **Direct connection** under **This phone** only after
Chord has asked and Android does not allow access. Tap **Off in Android**
to ask again when Android allows it. Otherwise the tap opens Chord's app
settings in Android. The row disappears when access is allowed and returns
if access is taken back. Earlier Android versions and iPhone have no row.

## Signing out on the phone

One confirmation explains that the phone's key is removed and another
pairing from a desktop is needed to return. Sessions on computers continue.

Before removing keys, the phone durably records its intent and stops
account following. Shutdown must acknowledge that its writers have stopped.
Account commands also finish before deletion. Failure leaves the deletion
failure screen and retains the intent for retry or restart. The client
signs the device removal and revokes its token. The same account deletion
path removes cached records and keys.

When removal cannot be delivered, the phone still clears its local account
and tells the person to remove this phone from Settings › Your machines on
a desktop. It cannot deliver that removal after deleting its credentials.

Private settings, rename and appearance calls carry the account generation.
A slow account call does not hold the pairing state lock. Its reply is
checked against the generation again before use; a renamed label is kept
only in the account that requested it. What Settings last read is discarded
when the phone leaves the account.

## Account appearance on the phone

Account look and theme records determine modern or terminal, light or dark
or the system preference, palette colours, and colour-dot backgrounds with
grain and the cards' share. The desktop's painter supplies the contrast
guard. A newer record schema is ignored. Unknown appearance values fall
back to the phone's default. Custom CSS is removed before the appearance
reaches the page. Text size follows the phone's own setting.

The account reader refreshes its feed every minute. The page reads the
sealed cache once on unlock and when the follower reports changed records.
There is no appearance timer in the page. The painted look stays in memory
through a lock. Signing out, removal or a different account clears it.

## Privacy

Every paired phone can [run commands the agent offers](#commands-offered-by-the-agent)
on a computer open to it. Treat an unlocked, paired phone as access to
your shell. Someone holding it can ask the agent to write a command and
then run it as you. They can already direct the agent and change its
permission mode. Checking the conversation stops a faulty or altered app
from submitting its own line directly. It cannot stop someone asking the
agent to offer that line. Reads only and Plan restrict the agent. A command
you run can still change files or use your credentials.

A paired phone can [make projects](#making-projects-from-a-phone) on a
computer with **Use this machine from my others** on. It receives project
repository addresses and the places where it can make a project.
In those places the phone can see [one level of folders](#opening-an-existing-folder),
which are repositories and which are projects. It can ask which known
agent settings and instructions are present, see whether the agent
trusts the folder and grant trust when starting there. These calls
reveal no file contents. The computer uses its own Git access. The
phone cannot send a login or make or read SSH keys.
The computer keeps the first message you send while a clone is running.
The phone keeps project drafts with its other sealed drafts.

Android WebView and iPhone WKWebView run a presented page’s inline
scripts in a sandboxed frame with an opaque origin. The page can see
what you type or tap inside it. It can use that input to choose which
images, stylesheets, fonts, films or sounds to request from its folder on
the computer.

On Android scripts run immediately on supported devices. They can
send information out in DNS lookups, including what you type and
the contents of files the page can read. Keep sensitive information
out of presented pages and their folders. With scripts off, Chord
removes link elements that can request lookups and connections before
the browser displays the page.

The phone serves a fixed enclosing document at a private address. Its
content security policy applies to the page inside it. This lets the page
run inline code without enabling inline scripts in the app. The policy
allows inline styles and local data and blob URLs for images, fonts and
media. It blocks remote images and styles, fetch requests, WebSockets,
workers, remote frames and form submissions. The enclosing policy also
blocks the page from navigating itself to another site. Some browsers
show an error in the frame after such an attempt. The sandbox blocks
popups and access to the app’s document, cookies and storage. Chord
disables history methods in subframes.
Changes to a page’s address fragment can still add history entries.

On Android the app installs its command and device credentials only in
the main window. An opaque frame’s messages have a remote sender address
and cannot call local commands. Keeping the command credential out of
frames also protects pending channel replies, which can be fetched
without the usual command permission check. WebViews without support for
sender identification, document start scripts or proxy overrides show
static HTML only.
On iPhone the command credential is installed only in the main window.
The system message handlers check the sending frame. Its request address
alone cannot establish that a message came from the app.

Chord removes WebRTC connection constructors when subframe documents
start. Android skips that step for a frame’s initial empty document.
Chord uses Trusted Types to prevent a JavaScript URL from running
code there. The page itself can still create HTML and scripts.

On Android the web view blocks network loads. Before running a page,
Chord waits for a proxy override that directs connections to an unused
local port, including connections to localhost, loopback and link-local
addresses. Explicit DNS prefetch requests can still reach the resolver.
On iPhone the release app waits for WebKit to install a rule blocking
HTTP and HTTPS. If compilation fails twice the viewer reports that
it cannot show the page.

On Android, unlock Chord with a fingerprint, face or screen lock.
Android keeps the biometric data and PIN private. If Chord still says the
phone is locked, lock the phone, unlock it and try again.

Local drafts, attachments, pending answers, saved conversations, pictures
and presentations are encrypted and excluded from backup. They do not
transfer to a new phone. Signing out, removing the device or removing its
screen lock makes the saved copies inaccessible. On iPhone, a fresh
installation clears any credentials left by an earlier installation
before it opens.

A message or an answer left in the account is also kept as the sealed and
signed request that carries it, in a file of its own in the same storage. The file is
encrypted with the account's keys and needs no key to be sent, so that it
can go while the phone is locked. Its images are kept the same way, sealed
in parts of up to 900 KiB, each in a file beside it. Where the message could not be saved with
the others, the phone reads it back from this file when it next starts, and
it goes on under the same id. A file that can't be read then stays for the
next start. The files are deleted once the message has
ended, or once the message is 35 days old, which is well after it can last be
sent, and with everything else on sign-out, device removal or removal of the
screen lock. A small file beside it says whether a request with the message
has left the phone, whether the message was taken back and what the account
last said of it. The phone also keeps the ids of the computers that collect
messages and of those that collect images, and until when the account asked it
to wait before it sends more. None of these files holds a word or an image
of a message in clear.

The account service handles device registration, public keys, tokens and
connection information. Synced record contents are end-to-end encrypted;
the service stores ciphertext. The relay carries end-to-end encrypted
session traffic between the phone and the machine running the agent. Neither
service can read those encrypted contents. They still receive the network
addresses and routing information needed to deliver them. The agent and its
provider receive messages on the machine under that agent's own terms.

To set up a [direct connection](#direct-connection), the phone and
Mac exchange private IPv4 addresses and the Mac's temporary port inside
the encrypted session. The phone can make one TCP connection per offer.
Other devices on the network can see the temporary open port and may
observe addresses, timing and traffic volume. A device with the same
address on a different network can receive the start of a TLS handshake.
The phone checks the Mac's key before sending the secret. Session frames
remain end-to-end encrypted.

For a [message left in the account](#messages-left-in-the-account) the
service sees:

- which phone wrote to which computer;
- when the message was written, left there and ended, and whether it was
  collected, taken back, refused or ran out of time;
- how large it is sealed, which is padded so that it says less of the
  length of the words;
- for a message with images, how many sealed parts they are in and how large
  each is, which is padded too. That tells that there are images and about
  how large they are together;
- how many messages the account has waiting, and how many it left in the
  latest minute and that day.

On Android a message can be sent
[with the app closed](#with-the-app-closed-on-android). The service sees the
same of it then, and the phone's network address, as with any request. That
request carries no sign-in, only the signature the message was sealed with.
Android itself runs the work, and its request for that names neither the
message nor the computer. Nothing of the message goes through Google's
services.

To [tell of a message that was not sent](#messages-not-sent), the phone asks
the account how it ended, signed in as usual, at a time Android was given
without the message. It keeps the message's id and what the user was told of
it in a small file beside the sealed messages, and no words. A computer that
tells the phone does so in an [event](#host-notifications), sealed as any
other. From when the event comes, the service can guess that it follows the
refusal of a message.

The service does not see the words, the images, how many there are or of what
type, the session, the project or why a computer refused the message. The
sealed parts are put into and read from the service's storage at Amazon,
which sees the network address of the phone and of the computer. It can often tell which session a message was
for by comparing its time with that of the records the computer syncs just
after. This holds for every message left in the account, also when the
computer is connected and gets it directly. A message that
[goes on to another computer](#when-the-session-moved) is a new message to the
service. It isn't told that the two belong together, but can guess it, since
the second follows the refusal of the first and has the same time of writing.

An [answer left in the account](#answers-left-in-the-account) is held and
deleted in the same way. The service sees the same of it, not what was
answered or to which request. A computer that refuses one since its request
was over says so to the service. A secret answer is never left there.

Once the computer collects a message or the phone takes it back, and 3 days
after it was written at most, the service gives it to no computer any more and
deletes the sealed message. The sealed parts of its images are deleted from the
storage a little later, by work that runs every minute. A part that was still
being uploaded as the message ended may arrive after that, so the parts are
deleted once more 76 minutes after the phone was last given an address to
upload one to. A computer that asked for a part just before the message ended
can still read the sealed part for up to 2 minutes, but gives the message to no
agent. The service keeps the rest for 30 days after the message ended, so that a phone that was off can
still learn how it ended. Which phone wrote to which computer is therefore
known there for up to 33 days.

Whoever runs the service can hold a message back, delay it, delete it or say
that it was collected when it was not. They can't read it, change it or
write one: the computer checks the phone's signature against the account's
keys and takes each message once.

Camera access is requested only to read a pairing code. Scanning on Android
uses Google's ML Kit barcode scanner through Google Play services. Camera
images and scan results are processed on the phone, as [Google's ML Kit privacy
terms](https://developers.google.com/ml-kit/terms#privacy) describe. The typed
code works without a camera or Google Play services.

ML Kit includes Google's datatransport libraries, which can store diagnostic
events on the phone and send Google usage figures over HTTPS. Google's
[data disclosure](https://developers.google.com/ml-kit/android-data-disclosure)
includes device and app information, installation identifiers, performance
metrics and SDK events. These reports are separate from Chord's end-to-end
encrypted account and relay traffic. Chord adds no analytics of its own.

The included ML Kit initializer and component-discovery service, and
datatransport's backend-discovery service, job service and alarm receiver,
are all non-exported. The job service also requires Android's
`BIND_JOB_SERVICE` permission. These components are enabled in the APK.
Neither Chord nor its scanner plugin offers a switch to turn this reporting
off. Removing the datatransport libraries outright would leave ML Kit's
references to them unresolved.

## Connection recovery

A lost direct connection sends unconfirmed frames back over the relay
in order. The phone [checks the session](../direct-connections.md#is-the-session-still-there)
at once. It allows up to 15 minutes while both paths are quiet. The usual
10-second wait starts when the broker answers a foreground check, the phone
renews successfully or the Mac announces a new connection that calls for a
check. A brief pause during the switch shows no notice.

The sessions list and open conversation allow 12 seconds for each computer
to reconnect. The phone keeps the last live rows and their colours during
that time. A relay restart, a discovery reply and a failed attempt to open
the computer all share that time. Returning to the foreground or unlocking
the phone gives a computer a fresh 12 seconds when it was connected on
leaving or within the past three minutes. The same grace applies while
opening an online computer, even before its first list arrives.
A computer already shown as
offline or asleep keeps its card and dimmed rows. A connection that
returns shows live rows immediately. After three continuous seconds, the
length of the first two retry pauses together, a new interruption gets
its own 12 seconds. Discovery asks again after 1, 3 and 7 seconds. The
interval also allows for a ten-second peer check, a one-second retry pause
and a second for the reply.

After 12 seconds the list dims the rows and shows one line with Try now
per computer. “Looking for” means the computer has yet to answer discovery.
When discovery succeeded but the connection or list is still pending, the
line says the computer is online but isn’t answering. A computer reported
offline has an offline notice. While the relay itself is
unreachable, one line above the list replaces the individual cards.
Settings observes the same grace. “Loading sessions…” appears only
during initial discovery with no rows and an empty search. A reconnect
leaves an empty list or search result in place. Removal, refusal, an
incompatible version and an explicit sleep report take effect immediately.
Each call needs an authorized live session throughout.

The phone reopens a lost session as soon as the computer is online
when the session lasted at least three seconds. Shorter connections
count toward the retry delay even when the list arrived.
It waits up to five seconds each for publication, the accept, the greeting
and the list or replay on the first attempt. Each failure doubles these
limits up to twenty seconds. The relay handshake has its own ten-second
limit for the accept. Repeated timeouts can trigger a
[fresh relay connection](remote.md#when-the-connection-goes-away).
A working connection resets the stage limits. After a failure the phone
retries an online computer after one second, then two, then four seconds
between attempts. A successful replay from the
same running computer updates the previous list in memory. The phone waits
for a ping reply queued behind those events before using any run. Without
a complete list or when replay is unavailable, the phone requests the
[fields for the list](remote.md#the-sessions-a-machine-holds).

On return the phone retries a failed address lookup and checks the retained
broker connection alongside refreshing the account and device list.
After one second of silence following the check, the phone prepares one
renewal while keeping the connection and sessions. An answer during
preparation cancels that renewal. A successful renewal on the same
broker keeps the sessions. A failed renewal leaves the original check
running until its response deadline. When a check is already in progress,
the phone uses its original send time for both the one-second renewal
and the response deadline.

When reconnecting from scratch the phone looks up
the relay address while checking the account keys. It verifies the
device list before connecting and asks who is online as soon as the
relay is ready. A phone that closed its connections after three minutes
away starts fresh without a check.
A failed broker connection retries after half a second to one second,
doubling up to a minute.

A foreground check has a 30-second limit. Each socket write while a
publish is pending restarts that limit until the check is issued. After
the check is sent, only socket reads extend its three-second response
window, within the remaining limit. The phone probes retained sessions
on return to the foreground, after the broker check and on renewal.
After a foreground check or a failed direct connection only the reply
to that ping settles the probe.
Other probes accept newly delivered data on their own session. The
[probe timers](remote.md#when-the-connection-goes-away) allow for a
slow upload or output ahead of the reply.

A metered flag change under one network handle checks the broker without
renewing. A new handle, or online after offline, renews on the current
broker and checks the relay address in the background. A ticket due for
renewal requires a fresh lookup before connecting. The phone disconnects
when the account no longer allows the relay. Repeated reports neither renew nor add
journal entries. A local VPN can conceal
underlying moves, so socket failure and foreground checks remain necessary.

| Loss or lifecycle event | Detection limit | Visible result |
| --- | --- | --- |
| Idle broker stops replying | Normally the next 60-second ping and following 60-second response window; blocked TCP writes can take longer | Reconnect begins and retains rows during grace. |
| Foreground broker check | Renewal starts after one second of silence. The original check allows three seconds, extended by reads within the limit above. | A successful renewal keeps the sessions. |
| Silent peer after a broker reply | 10 seconds from the first handoff of the ping's frame or the start of the [short wait after a failed link](../direct-connections.md#is-the-session-still-there), whichever comes later | The phone retries and keeps the conversation and draft open. |
| Interrupted relay or computer connection | 12 seconds from the first interrupted list | The list and conversation report continuing trouble. |
| Discovery after broker return | 31 seconds | An unheard computer shows as offline. |
| Missing frame exposed by a later frame | 2 seconds without in-order progress, 4 seconds per held frame | An unrepaired gap ends the session and starts a retry. |
| Background | 3 minutes | Connections close; returning retains rows and reconnects immediately. |
| Explicit removal, refusal, sleep or incompatible version | Immediate | Machine state changes immediately. |

Keeping an idle background connection uses an MQTT ping request and response
after 60 seconds without outgoing traffic, plus the socket's TCP/TLS overhead.
Account records refresh every 60 seconds and the relay device list every five
minutes. Subscribed session activity continues to arrive. No periodic
application session ping is added for background retention. Android may
suspend the app earlier; three minutes is a retention limit, not a wake lock.

Before scheduled renewal the phone
[checks the relay address and requests a fresh ticket](remote.md#when-the-connection-goes-away).
A ticket lasts 15 minutes and the phone renews before minute 13. When
discovery fails, the phone keeps the connection and retries. It uses an
access token only when the service supplies an address without a ticket.
Sessions continue across a renewal on the same broker. A move ends the sessions and marks computers offline
until the phone hears them on the new broker. The phone ignores presence
and disconnect messages from connections older than the latest verified
one for that computer. A failed network switch closes the old connection
and starts connecting again. A failed scheduled token renewal keeps the
old connection and retries after 15 seconds. Foreground checks,
network changes and the broker's return restart the machines' retry delays.
Conversation retries restart at one second when visibility or connectivity
returns.

A gap in the frames may last two seconds and hold at most 256 later frames.
The two seconds begin when a later frame first exposes the gap. A receiver
that pauses takes the frames it finds in order and goes on. A missing frame
or a reorder gap that outlasts the window ends the session.

A receive queue holds at most 800 frames or 4,096,000 bytes. It pauses
socket reads when full and resumes when the consumer releases space. A
queue overflow never deliberately discards part of a reply. Ending the
connection releases a paused producer without waiting for the consumer.

Devices that both advertise [frame repair](remote.md#frame-repair)
can fill a gap or recover a missing last frame without starting over.
With output outstanding a connected host can drop the reader after
20 seconds of silence. A session that has used a direct connection has
[its own limits](../direct-connections.md#limits-on-sending-without-an-answer).
Upload progress can extend the ordinary relay limit as described
under frame repair. On return even older phones can receive a sealed
close while the host still remembers the session. A missing frame can
delay that close until the gap times out. The phone then retries with
replay or a new list. If the close is lost or forgotten, current phones
also probe after 15 minutes of quiet. Older phones can remain stale until
a disconnect or session expiry.
The phone keeps [large uploads](remote.md#when-the-connection-goes-away)
available across a broker takeover, including a change during an image send.
Older devices rely on renewal to resend recent frames. A large record and
later replies share one ordered stream, so later replies wait for that
record. A timeout opening or following a list closes that attempt.

### Connection records

Both apps keep `relay-events.log`, at most 32 KiB, containing Unix millisecond
times and fixed connection, renewal, lifecycle, network and session-ending
categories. The number after `renewed` counts sessions held across the
connection change, both hosted and outgoing, including sessions waiting
for a greeting. It excludes record checks. The relay client records
`peer-gone` when a disconnect notice marks a peer offline, with the class
`phone`, `computer` or `unknown`. It records `peer-reconnected` when it
verifies a new connection number for a known peer. `peer-takeover` means the replacement announcement
arrived during the two-second wait (`peer-hold`) after a disconnect notice
while holding or opening a session. The word after `dropped` distinguishes a
deadline, network or identity change, failed renewal, transport error,
disconnect, refusal or takeover.
A `session-ended local-gap` means this receiver
ran out of time or space for out-of-order frames. A `session-ended peer-gap`
means the other end reported a gap. Either can happen when a frame is
delayed. Neither establishes where a frame went missing.

On the opening device, `open-not-published` means the request ran out of
time locally. `open-timeout` identifies the unanswered step.
`accept` means the session was unavailable at the caller's deadline,
`hello` the greeting, `list` the initial snapshot and `replay` the ping
following replay. `open-renewal` records a request for a fresh connection.
A peer close alone does not establish a timeout. `stream-renewal` means
[stalled delivery](../direct-connections.md#renewing-the-relay-connection)
prompted a fresh connection for an established session.

On the phone, `conversation-drawn` gives milliseconds from tapping the
session row to the first frame after the thread mounts. Other ways of
opening a session start the clock when the conversation is created.
The remaining times share that start. They mark completion of the local
cache read, the conversation follow, the run snapshot and the history
read. A dash means that stage had yet to finish when the thread appeared.
A cached conversation can appear before either remote read finishes.

On a host, `session-ended peer-close` can include the last stage reached.
`before-hello` means the host received no complete request. `before-reply`
means it had a request but had yet to encode an answer. Otherwise `watch`,
`client` or `auxiliary` identifies the kind of session. An encoded answer
can still be waiting for delivery. A negotiated session that finishes
locally records `local-finish` or `interrupted-finish` when the send queue
could not drain.

`direct-ready` records a link accepted for the session, `direct-joined`
the switch to sending over it and `direct-ended` its end. Each end includes
its reason even when it repeats, such as `direct-finish` for an orderly
return to the relay or `direct-receipt` for stalled confirmation. These entries
contain no addresses or device names. The conversation shows no indicator.

To trace a [direct connection](../direct-connections.md), compare the times
on both devices. Look for `direct-negotiated` on both, `direct-viewing` on
the phone, then `direct-ask` and `direct-offer` on both. The phone queues
the ask and the Mac queues the offer. The other end records each on receipt.
The Mac closes the listener after accepting proof or when the offer ends.

Each additional category below has the prefix `direct-`. Each app records
the same category at most once a minute while the journal is open, even
across sessions. Several computers can contribute entries in that minute.
A missing repeat does not establish that the step was skipped.

| Category after `direct-` | What happened |
|---|---|
| `setup`, `host`, `phone` | The relay runner received the configuration, then installed the Mac or phone driver once it had the identity and, on the Mac, hosting. |
| `disabled`, `bridge` | The feature was off, or the Android plugin was unavailable or returned an unreadable answer. |
| `peer`, `hello` | At the greeting, the peer platform did not qualify or the local greeting included both capabilities. |
| `no-repair`, `no-path`, `negotiated` | A greeting lacked frame repair, repair worked without direct paths, or both greetings agreed to both. |
| `unviewed`, `viewing`, `no-session` | No conversation on this machine was selected, the phone selected one, or it lacked a negotiated session for that selection. Selection waits for the conversation follow and the first load of agent requests. |
| `locked`, `background`, `sleep`, `network` | The phone was locked or in the background, the computer was going to sleep, or a network change or wake cancelled the attempt. |
| `authority` | Access changed or verification is missing or expired. A pending ask can proceed after a fresh verified read. A device that cannot verify an older removal or a listed device's certificate never gets a verified read and stays on the relay. |
| `wait` | The next ask must wait for the rate limit or retry delay. |
| `offline`, `transport`, `untrusted` | Android lacked a default network or its capabilities, reported an ineligible transport, or failed a trust, validation, VPN or captive portal check. |
| `interface`, `address`, `changed` | The phone could not use the interface or select one private address. `changed` means a snapshot or the attempt generation no longer matched. |
| `busy`, `limited` | The Mac was occupied or had accepted an ask within ten seconds. |
| `watch`, `route`, `bind` | The Mac could not monitor network changes or find a qualifying route and subnet. Either end can fail to bind the socket. |
| `listen-failed`, `accept-failed` | The Mac stopped before producing an offer or after offering without completing the connection. |
| `stale`, `invalid` | The record did not match a current attempt or the offered endpoint failed the phone's checks. |
| `permission`, `deferred`, `denied` | Android's question was launched, the opportunity to ask passed, or permission had already been refused. |
| `dial`, `dial-failed`, `connect` | The phone started a dial, the dial ended before ready, or TCP could not connect. |
| `wrong-endpoint`, `handshake` | The Mac rejected the socket addresses or a candidate failed before delivering its proof. The listener can still accept another candidate. |
| `tls`, `proof`, `timeout` | TLS failed, the proof or ready exchange failed, or the attempt expired. |
| `join`, `leave`, `finish` | A switch to the link failed, the return to the relay timed out, or the link finished in order. |
| `receipt`, `pong`, `write` | A receipt stopped advancing, a ping went unanswered, or a write failed or timed out. |
| `closed`, `returned`, `lost` | The stream closed, the peer resumed sending on the relay without finishing, or the path failed without a more specific cause. |
| `session`, `relay`, `replaced` | The session ended, relay service stopped, or a new selection, ask or resume replaced the attempt. |

The client records `upload-stalled` after three seconds without
upload progress and `upload-replay` when a new connection
takes over with a batch still waiting.

On the phone, `follow-open`, `follow-hello`, `follow-list`
and `follow-replay` mark the start of each wait. The number beside
`follow-hello` is the stream opening time in milliseconds. `follow-live` and
`follow-retry` include the total time for that attempt. Attempts for
different machines can overlap. The journal contains no device names,
identifiers, addresses or message contents. Older complete lines are discarded as the file fills. On a desktop
it sits beside the other relay state in `~/.chord/remote`; it can be read with
`cat ~/.chord/remote/relay-events.log`. Android keeps it in the app's private
no-backup folder. A debuggable build can read it with
`adb shell run-as <application-package> cat no_backup/relay-events.log`.
For a release build, an authorized ADB shell can request a copy in logcat:
`adb shell am broadcast -n com.elvalabs.chord/.RelayDiagnosticsReceiver -a com.elvalabs.chord.RELAY_DIAGNOSTICS`,
then `adb logcat -d -v raw -s ChordRelay:I '*:S'`. The receiver requires
Android's privileged `DUMP` permission; ordinary apps cannot invoke it.
It reads only the bounded connection journal. There is no diagnostics screen.

## Last listed sessions

The phone keeps the last rows listed by each connected computer.
Computer labels are kept too, so
those computers and rows remain available after an offline restart.

Closing access discards saved private rows. Restored rows are dimmed, with no unread
attention, running turn or pending requests. Opening one reads the phone's
conversation copy when available. A live list replaces its saved rows,
including an empty list. A session listed live also replaces its saved
row on another computer. When either end needs an update, the phone
shows the last rows it read and says which end to update.

A successful account listing removes saved data for computers no longer in
that account. A failed listing keeps the previous copy. Online observations
are checkpointed at most every three minutes, with immediate saves for row
changes and when a computer goes away. Online rows keep the account's
last-seen value; an away row also uses the phone's latest observation.

The saved labels, identifiers and last activity share the bounded,
account-bound sealed history store. Sign-out and removal of the screen lock
clear it. An oversized refused list save is logged and discards the previous
list rather than retaining stale labels. The list holds no conversation
text or images.

## Catching up an open conversation

A conversation opens on its last part. Scrolling near the top reads earlier
turns above it while the visible message stays in place. Show earlier
messages also reads the next part. A desktop without parts returns the
whole conversation.

When a session [goes on from its notes](sessions.md#going-on-from-the-notes),
scrolling up or tapping **Show earlier messages** continues into each
earlier conversation. “Went on from its notes here” marks the start of
each fresh conversation. Tap **Briefing** under the message that carried
it to read what the agent was told. Going back leaves out the conversation
it replaced. A missing transcript does not hide the ones before it.
When a transcript exceeds the reader’s limit, the divider above its
first available message also says that the start is missing.
An open thread marks the switch as soon as the computer reports a
linked run or the message carrying the briefing arrives.

Compaction uses the same divider as the desktop, with its reason and token
counts when reported. Earlier items stay above that divider. When a
compaction ends, the phone reads the transcript again. A live divider is
provisional and is never saved. A successful history read drops provisional
dividers that were present when it began. The transcript alone supplies
lasting dividers and the sealed copy. The phone retries a lagging transcript and reads again when the next turn
ends after a compaction;
a harness that records no boundary leaves no lasting divider. Reading
earlier parts keeps each transcript boundary once.

After a gap or lost connection, the phone asks from the last history item
it read. An item the desktop no longer knows replaces the thread with the
tail, so rewinds and compaction do not leave obsolete turns on screen.
The phone commits a read together with its snapshot and the events around
it. A failed read preserves the thread, its cursor, the outgoing message
and the delivery status of an answer in flight. Absence proves a held
message was not taken only when the phone read its
cursor before sending and has joined every item since it without a missing
cursor or shortened content. Otherwise delivery needs more evidence;
a shortened read without a current receipt asks the person to decide. Before declaring a message absent, the phone reads once more.

The phone retries with growing pauses, up to a minute, and tries immediately
when it catches up after reconnecting. Retries pause while the app is locked
or hidden or the machine is disconnected. An empty or missing history keeps
messages already shown and is checked three more times in the background.
A snapshot alone updates live state without replacing the thread.

A previously opened conversation shows its saved text immediately, including
while its computer is away. A refresh that still needs retrying after 12
seconds shows “Catching up…” while the computer is reachable. Losing the
connection clears that notice. Once the computer is reported away, a single
line names it and says the conversation goes on when it is back.

History saves run on a worker without
holding the page or the account lock. At most 1 MiB is kept per conversation
and 8 MiB in all, before sealing. Older complete turns leave a conversation
first; the least recently opened conversations leave the cache first.
Opening a conversation updates that order; background saves do not.
A damaged cache is ignored and can be replaced by a live read.

When a computer without a window cannot tell which conversation is the
latest, the row says so. Until the computer can tell, the phone cannot
[resume the session](sessions.md#after-a-restart) or move it to another
machine.

A missing session stays visible while its machine is away and for five
seconds while the machine is followed. If it is still missing, the phone
says it is gone, stops showing work in progress and keeps the conversation
and composer available.
Opening a conversation while its machine is disconnected waits for the
connection and reads it automatically when it returns. A first read
interrupted by disconnection also waits. Other first-read failures explain
the error and offer Try again. Returning to an active conversation resets
its retry delay to one second after the immediate attempt.

## Reading parts of a conversation

The phone shows the [MCP app](sessions.md#mcp-apps) name and says
to open it on the computer. Apps from other servers also show the
server name. A past app is marked as no longer running.

A desktop advertising `historyParts` accepts a `part` on its history read.
An empty part asks for the tail; `before` and `after` name an item's opaque
cursor. Each answer includes the cursors of its items, whether there is
more before or after, and whether the named item was missing. A missing
cursor returns the tail. A cursor names content, so a rewind cannot reuse
it for different words. Without a part, the desktop returns the whole
history as before. A desktop that predates parts ignores the part request
and returns the whole history.

With `historyContinuations` in the phone’s `can` list, a read by held
token returns at most one part of one conversation. The computer follows
the recorded `from` links, stopping at a repeated id. Each item carries
its conversation’s opaque `scope`, and the first item of a fresh
conversation carries `wentOn`. The part names the current scope in `head`.
Cursors and image references belong to their original conversation.
An answer to `after` can include the newest 256 scopes in `chain`, newest
first. When a repaired link puts a conversation between two saved scopes,
the phone keeps the newer side and offers earlier messages. Paging up
reads the missing conversations and then the older messages in order.
While the reader is scrolled up, the phone keeps both sides until a later
catch-up with the reader at the foot, or the next opening. Unlocking
while the conversation is still open keeps the same message in view.

Paging up starts in the conversation that holds the `before` cursor.
When the computer cannot read that conversation, the phone shows the
error and keeps the cursor for another try. The computer can skip that
conversation only when it confirms the conversation is gone.

Farther back, paging past an unreadable conversation shows the next
earlier messages the computer can read. The reply omits `chain`. At the next
catch-up with the reader at the foot, or on reopening, the phone keeps
the newer side of the gap and offers earlier messages again. Paging up
then retries the unreadable conversation. When no earlier messages can
be read, the phone shows the error and keeps its place for another try.

Within the newest 256 scopes, a `before` reply includes `chain` when
every intervening conversation is either gone or was read successfully
and contained no messages. It lists the scopes from the requested one
through the one returned. The phone remembers that sequence even before
its first catch-up and keeps the messages together while it matches.
Older computers may omit this confirmation.

Even an empty catch-up can name the first retained item of a linked
conversation in `start`. When that item starts the phone’s saved history,
the phone offers earlier messages again. A new id with no recorded
link gets the same retries as an empty read before replacing saved text.
After a switch the phone keeps what it read, catches up to the end of
that conversation and reads forward into the next. With an older phone
or computer the history covers only the current conversation.

History cursors also identify the prefix already read. A changed prefix returns a missing cursor; newly appended subagent events can arrive as additions to that prefix. The phone joins additions by item identity and rebuilds the joined history so that a call and its result belong together across pages. Transcript reuse includes the subagents’ file metadata.

Parts prefer complete turns and target at most 60 KiB compressed with
Zstandard level 3, with a second bound of 512 KiB before compression.
This leaves room for framing within one second at 512 kbit/s. An oversized turn spans item pages with continuous cursors. Tool details
are shortened oldest first before splitting; spoken words are shortened
only when one item cannot fit. A page reports shortening explicitly. Images come as
references. The readers' own retained-history limit still applies.

A part that starts after the agent made its current list of steps carries
that list as `plan`, with the user’s messages the work answers and when
the list last changed. It is left out where the part holds a list, where
the user has written since, and where the list is a subagent’s. The
snapshot of a running session carries the same field, from what the agent
said in that run. Both hold at most 256 steps and 16 KiB of their words;
a longer list is left out whole. The desktop does not use the field.

A relay reply can carry at most 16 MiB before compression, including its
record header. A larger reply reports the size limit while keeping the
connection available. A transcript's file size can differ from the history
reply's size. Histories beyond that limit cannot be read in full over the
relay.

## Message authors

A message names its plugin, its sending session, or Chord when the machine
kept that author. Messages without an author read as the user's own,
including those from older machines and histories whose harness does not
preserve message ids. A waiting message from the user or a
plugin offers Take back. A plugin's words are removed without being put in
the composer. Another session's and Chord's messages cannot be taken back.

## Folding projects

Open **View** above the sessions list. Under **Group**, choose **By project,
Needs you on top** to collect requests above the projects, or **By project**
to keep them in place. Under **Order**, choose **Last used** or **Name**.

Tap anywhere on a project heading to fold or open it. **Collapse all**
and **Open all** in View apply to the projects in the current list,
including those under Inactive. The phone remembers the folds across
starts. It keeps up to 512 folds on this phone and forgets the folds of
computers removed from the account. The demo keeps them only until you leave.
New activity updates the heading and leaves the project folded.

A project stands under Inactive where its computer has it, by
[the desktop's rule](sessions.md#active-and-inactive) and its settings,
unless a session in it needs you. For an older computer, or one with no
window, that is a week without activity.

A folded project shows one dot after the computer name. A ring means a
session is asking. Otherwise the dot shows the first state that applies,
unread, working (pulsing), recently active (green) or older (yellow). It is
grey when they are all under **Earlier** and none of these states applies.
The number beside it counts sessions asking or unread, each once.
A session you stop on any device keeps its unread mark and sends no alert.
Children count where they appear, even under a folded starter. **Done**
and sessions already pinned under **Needs you** are left out.

An away computer's folded projects show a hollow dot. The screen reader
reports the last known activity. The notice goes under the first open
project above Inactive. Moving the notice leaves Inactive unchanged.
When every project is inactive, the first stays above Inactive. Folding
it hides the notice. The computer's chip still shows that it is away. Search looks
inside folded projects. Clearing the search restores the previous folds.

[Chats](sessions.md#chats) stay on the computer. They have no phone rows
or alerts. The computer recognises older phone apps by the verified
platform on the relay. Messages already queued to a chat remain under
**Waiting messages**. A session a chat starts in a project stays in that
project after the chat closes.
With older computers the phone can recognise a chat by its folder. Known chat tokens
survive an update to the computer. A project name alone
cannot identify a chat.

## Sessions started by sessions

A project's main sessions follow the [desktop's Earlier rule](sessions.md#what-a-row-says).
A session moved into Earlier on its computer is there on the phone too.
Tap **Earlier · 8** to show the eight older rows below the line.
Search includes folded rows. Clearing it restores the folds as you left
them. The phone keeps Earlier, Done and starter folds for the life of the app.

Sessions started by another session fold beneath it. The starter's row
counts each child once. A question or an unread result counts as
**needs you**. Of the rest, only a child at work counts as **running**.
An open child at rest counts as **done** and has a grey dot.
A live terminal whose computer cannot report whether it is working
counts as **open** and stays above **Done**.
Opening the count shows current children first. A child with a descendant
at work or needing you stays with them. **Done** opens the
finished children below them. Children can have folds of their own.
A rounded line joins the starter's dot to its count and continues to the
children when the count is open.

With Needs you first, a child that needs attention appears once at the top,
with its starter's name when known. Its starter's count still includes it.
By project keeps a highlighted request beneath a folded starter. Tapping
the request opens the child.

A child whose starter is missing or on a machine excluded by the filter
stands on its own while open, asking or unread. A closed, read child
appears only through a listed starter, including in search. A session
without a known starter appears as a main session. A cycle in the
starter records leaves its sessions reachable.

Reading a finished child can hide its row while the conversation stays
open. Its history and reply box remain available. A notification can
open it directly. A child started by an agent outside Chord has no
starter row and follows the same rule as one whose starter is missing.

### Starts and review rounds

When a session asks to start another, open the asking session or tap
its permission notification. The card shows the project, the first line
of the prompt, any worktree and the account named by the computer.
**Allow once** permits this start. **Don't allow** refuses it.
Where offered, **Always allow in this project** shows which sessions,
project and account it covers. It keeps the same
[standing answer](orchestrator.md#what-the-user-is-asked) as the computer.
A review past its limit offers **Allow one more** and **Stop here**. A
team's approval past its rounds has [a card of its own](#following-a-teams-run).

Each question has its own notification, even while another is on the
computer's screen. The first answer closes the card everywhere. An
[answer left in the account](#answers-left-in-the-account) names the
same question and expires like any permission answer. A question
withdrawn or lost with its window takes no further answer.

Both devices must support these cards. Terminal sessions, secret requests
from Chord tools and opening web pages need the computer. Folder trust
is a separate choice when [starting a project](#making-projects-from-a-phone).

## Team approvals

### Following a team's run

In the conversation of a team's lead, the line under the title says where
the run is: **Planning**, **Building**, **In review · 1 of 3** or **Waits
for you**. The count is of the approvals that are in, and is left out while
the change is being made. With nobody at work it says only the count, as in
**2 of 3 approvals**. In a member's conversation the line says what that
member does. Tap the title to open the run.

The sheet lists the run from its plan to its hand-over. Tap the plan, the
hand-over or an approval to read it. An approval shows what was asked for,
when, and a way to that session. **Build** opens the builder's session.
Going back leaves one view at a time.

An approval that has used up its rounds has a row above the message box,
such as **Reviewer waits for you**. Several share one row, which opens the
run. The row makes room for the keyboard. In the sessions list the lead
stands under **Needs you** with the same words until the approval is
settled. The list says nothing else of a run.

When the lead itself asks for another round, a card takes the message box's
place. Its first line opens what was asked for. **Allow round 4** lets the
lead go on and **Stop here** refuses, which leaves the approval waiting.
Until the phone knows how often the approver has asked, the card says
**Reviewer wants another round** and the button **Allow another round**.

### Answering an approval

Open the approval that waits. **Allow round 4** gives the approver one more
round. **Waive…** asks for a reason and says what the plan or the change
still waits for. The waiver is for the work that was on screen when you
tapped **Waive…**. The buttons take a press half a second after the sheet last
changed. The sheet closes once the computer has taken the answer.

- A reason you have typed is kept for that approval through a lock, a
  restart and a refusal, until the approval is settled or the run ends.
- When the computer refuses, the sheet says why. Nothing is sent again
  until you press.
- When the work has changed since you opened the approval, the computer
  takes no answer for it. The sheet goes back to the approval and shows how
  it stands now. Tap **Waive…** there to go on with the reason you typed.
- When the connection drops before the reply, the sheet says that there is
  no word from the computer yet. The phone reads the run again and never
  repeats the answer by itself. If the approval still waits, it says so,
  and whether the work has changed.
- When a round is allowed but the lead could not be told, a line above the
  message box offers **Tell the lead**. It goes once the approval is
  settled or asks for yet another round, or a new run begins.
- While the computer is away the sheet shows how the run stood and when.
  The plan and what was asked for show if they were read since the app
  opened, and both buttons are off until the computer is back.

A computer whose Chord does not share its runs shows the conversation
without this line, row or sheet, and the lead's question as an ordinary card.

### What the computer sends

A computer that offers `phoneApprovals` in its greeting shares a summary of a
[team's run](teams.md#a-teams-run) with each listed session in it.
The computer counts approved, kept and waived approvals for the plan or
the change. An approval that does not apply stays out of the count.
The lead needs attention while any approval has used up its rounds
everywhere it still holds. An open question takes precedence. Reading
the session leaves the approval waiting. The computer sends one permission
notification for the wait in place of a notice that the lead finished.

A server can report the count and what waits without a window. With a
window open the computer can tell the current step from the run and
the sessions at work, even when the lead is out of view. A window
following the run can also say what a member is doing.

The sealed list on the phone keeps the team name, who plans and builds,
whether there is a plan and a change, the standing of every approval
and the hand-over line and time. While the computer is away, the phone
dates the list by the last time it heard from the computer. A computer
without this capability still offers its usual question cards.

On a live connection, `phone_approvals` reads the plan, the approvals and the
hand-over. Each approval has its last verdict, any follow-ups, the
reviewer's session, the rounds used and allowed and any keep or waiver.
Folders are identified by name. Session briefs stay on the computer.

Every paired phone can allow one more round with
`phone_approvals_allow_round` or waive an approval with
`phone_approvals_waive` once it waits for the user. A waiver requires a
reason of up to 500 characters.
The computer checks the paired device, the listed session and its lead.
It checks the run, approval, round and work against what the phone read
in the same transaction that records the answer. A later answer cannot
replace it or grant another round. Ending a run invalidates its answers
even when the lead starts again with the same team.

An answer closes the matching question from the lead. A waiver tells
the lead that no new round is needed. Allowing a round lets the
requested action proceed. With no matching question the computer
sends the lead a message about the allowance instead. The reply says
whether the allowance reached the lead. A lost connection can leave
the outcome unknown. Read the run again on reconnect. These decisions
cannot be left in the account for later delivery.

## The agent's steps on the phone

While the agent works through a list of two or more steps, one line above
the message box says which it is on, as [on the desktop](sessions.md#the-agents-steps).
A question takes the message box’s place under the line.

Press the line to open the list upward. It scrolls inside itself, and with
the keyboard up it takes at most half of the conversation, and less on a
small phone. Opening it leaves the keyboard as it was. Press the line again or go back to close
it; the arrow at the top leaves the conversation at once. A question
closes the list until you answer.

The line stays through a lost connection and a lock, and an open list
stays open through a reconnect. Reading earlier messages does not change
it. A list that was finished before you opened the conversation shows only
as “Planned 6 steps, all done” in the thread.

A conversation opened in the middle of a very long turn, or a Codex one,
shows the line at once. The computer tells the current list beside what
the phone reads: from the running session, or from its records where the
list was made before the part read. A list the phone has read itself
counts first. A subagent’s list is never told.

In these cases the line waits for the agent’s next update:

- The computer or the phone has a Chord that does not tell the list.
- The agent took a message of yours in the middle of a turn. The line can
  be missing where the conversation is read again after that.
- Chord was restarted on the computer after the list was made, and the
  agent keeps no list in its records, as Codex does not.
- The list has more than 256 steps. Very long step names are cut short.
- The session has ended and its records hold no list, or the list was made
  before the start of what Chord reads of a very long record.

A computer whose Chord sends no steps shows no line.

A screen reader reads the line as a button that says whether the list is
open. Each step says whether it is done, under way or not started. Opened
from a keyboard, the list takes the focus and Escape gives it back to the
line.

## Answering on the phone

A question left at turn end opens the conversation with the message box.
It has no buttons. Reading it leaves the session under **Needs you**.
Writing to the session, stopping it or closing it clears the question on
every device.

A permission or a question with choices takes the message box's place, with its answers
to tap. With a keyboard connected, the arrows move between the answers and a
digit picks one. The digits show on the answers once a key is pressed on
that keyboard, and go when the app is left.

## Answers during reconnection

You can [leave answers in the account](#answers-left-in-the-account)
while a computer is away. Secrets always need a live connection.
The following limits apply to secrets and to devices or services
that cannot hold answers.

Permission and question buttons stay usable during the 12 seconds allowed
for reconnection. A tap without a live connection sends and queues nothing.
The card says “Not sent. Studio is reconnecting. Answer again when it is
back.” Narrow screens omit the last sentence. The notice clears when the
connection returns or the request changes. The owner must tap again.
Before sending, the phone checks that the same process, run and request
are still current. Locking the phone or leaving
the conversation clears secret drafts.

### Answers left in the account

An answer goes straight to the computer and is left in the account at the
same time, as a [message](#messages-left-in-the-account) is. It is used only
for the request it was given to, once, whichever way it came first. This
needs the same as for a message, and a computer that marks its requests.

While the computer is connected, the card waits a moment for it to take the
answer. Otherwise the answer stands in the request's place, with one of the
lines of a message under it, from “Sending” to “On studio”. It is kept when
the app is closed, also where the computer stays away. A request that was
not answered is not kept: after a restart of the app it shows once the
computer is back.

**Change** takes the answer back, in the account and, where it may have gone
there, at the computer. The request opens with what was picked and written
once neither will use the answer. The same holds where the account does not
take an answer that it may have from an earlier try: the line says “Not known
if it was stopped”, and the request opens again once the computer has said
that it will not use the answer.

| Line | What it means |
| --- | --- |
| Your answer, Allow once, came too late and was not used. | The request was answered elsewhere, or the agent went on. |
| Your answer, Allow once, was not used. | The line goes on with why: it waited 3 days for the computer, the computer was removed from the account, or the session was deleted or moved. |
| studio was removed from your account. Chord can't tell whether your answer, Allow once, was used. | The account or the computer may have had the answer before the computer was removed. |
| studio can't tell whether your answer, Allow once, was used. | Chord on the computer stopped while it gave the answer to the agent, or the answer is so old that nothing knows any more. |
| Your answer, Allow once, had already been used. | It was taken back too late. |

An answer [waits for 3 days](#how-long-a-message-waits), as a message does,
and the card says when it is dropped once it has waited for one.

Words of the user's own in an answer that was not used, or that nothing can
tell of, go back to the composer. A secret never does. The line goes away when the user writes, answers something else or
leaves the conversation.

A secret answer only goes straight to the computer. It is never left in the
account or written to the phone's disk. While the computer is away the card
says so, and to answer when it is back. Skipping the question can wait in the
account.

## Outgoing messages

The phone sends messages directly to the computer. When supported, it
also [leaves a copy in the account](#messages-left-in-the-account).

During reconnection a queued message that is not left in the account says
“Waiting to send”. After the grace period it says “Goes when … is back”.
The writer can take it back into the composer while offline.
Messaging sessions keep their composer while history is unavailable or a
session is missing from the list. Terminal sessions stay on the desktop.

Following wakes delivery when the machine returns. Failed attempts while
it is reachable wait two seconds before trying again, without a retry
limit. Messages go in the order written. A machine or agent refusal is
marked as not sent; a lost connection or unanswered call keeps waiting.

Waiting messages show their saved thumbnails even without a caption.
Reopening the app or unlocking the phone resumes delivery when the
computer is reachable. A refusal keeps the words and images together.
**Try again** sends that message without changing the current draft.
For an older message saved without its image, **Try again** opens the
picker so the writer can supply the missing image.

A failed message stands where it was written. After five minutes its
writing time appears beside **You**, as it does on a message that has
waited that long. Messages the agent takes stay in the order the agent
read them, and one read late keeps its writing time, on the phone and on
the desktop. What makes a message late, and what the agent is told of it,
is described under
[messages from another device](../integrated.md#messages-from-another-device).
The writing time goes with the message by the account's clock, where the
account has told the phone that its own clock is wrong.

**Remove** discards a failed message or one still waiting on the phone.
When a send reply went missing, the phone stops retrying and asks the
computer to withdraw the message. If the computer refuses, the phone
checks its receipts and history: a message the agent took stays in the
conversation, and any other is removed. When neither can tell, or the
computer does not answer, the phone warns that the message may still
arrive. **Remove** on a message with that warning always clears it from
the phone.
The phone immediately saves the removal and retries failed saves while
open. **Undo** restores the last removal for five seconds after it saves. Only the message id remains there so a
repeated refusal from the computer cannot restore the message. The copy
for Undo stays in memory. A saved message with neither words nor image
data is discarded on opening the outbox, unless its image made room for a
newer one.

Every attempt uses the same message id. After an unanswered attempt the
phone checks the run's receipts, then history, before sending again, also
when the run ended or the desktop restarted. A receipt or a matching
history entry prevents another send. A text match from a harness that
renumbers messages counts only when the phone knew the earlier number of
matches. Messages with the same text, such as pictures without words,
are matched in the order they were sent. Where an earlier one of them may
never have arrived, the phone can't tell whose the match is, and asks the
writer before sending again. The earlier one goes on saying that it may
still arrive. A transcript can keep the words without the attachments.
Missing or truncated history, or an unknown earlier count, can require
the writer to confirm another attempt. An already-sent
reply triggers a fresh read to find whether the agent took the message.

A computer that keeps what it has taken is asked first what became of a
message, and its answer counts over the history, except where the history
names the message by its id: then the agent has it. A message it holds for a
session that does not run has the session started again. When a user stops
a session, the host keeps unanswered questions and lets go of queued
messages. A queued message then cannot restart the session. When the
host itself shuts down, it keeps both. The phone marks a message the
host let go of as not taken and keeps its words. When the computer can't tell
whether the agent read a message, and its harness's history does not settle
it, the phone says so and offers **Send again**, which sends the words as a
new message. Nothing sends them by itself. A computer that
does not keep this is read by its receipts and history alone.

Where a session goes on on another computer, a message that no agent had
yet goes along. The phone then keeps it with the session on that computer
and asks there what became of it, however long that computer is away. A
computer that has answered for ten minutes that it does not know the message
can't tell either. Time in which it is out of reach does not count. A message
the first computer had not collected from the account
[is sent on instead](#when-the-session-moved).

A message removed while the computer refuses to withdraw it, and which
neither its receipts nor its history name, keeps its id. After **Undo**,
**Try again** sends it under that id, so a computer that had it after all
does not take it twice.

Drafts and untaken messages survive process death. Writes follow a
300-millisecond typing pause, flush when the page goes into the background,
and run alongside delivery. A failed save does not prevent sending.
Account generation checks prevent a late write from entering another account. Removing the screen lock erases
these words, including when removal is discovered at startup; leaving the
account deletes the independent key first, then the current, temporary and
set-aside files. Ordinary locking keeps them sealed and refuses reads
until unlock. A key without its file, or a file without its key, is an
empty outbox. The record envelope binds the file to its purpose and account.

A failed read is retried before any save is allowed. A failed key query
leaves the file in place. Words written while loading is retried stay in
the composer alongside the saved draft. Saved messages precede newer
queued messages, with one entry per message id. Delivery waits for loading
to finish. A listed destination is admitted for delivery without taking
the conversation follow from the session on screen.

Saving runs off the app thread, uses no account lock and releases the app
lock before writing. It never rewrites the account’s keys. A save
writes a temporary file, syncs it, renames it over the current file, and
syncs the containing directory. An error is reported as an unconfirmed
save, while sending remains available. Unreadable files are renamed beside
the current file, with at most one set-aside copy. A second unreadable
file replaces the previous set-aside copy so saving can continue.

The saved envelope contains session destinations, draft and message
text, attachments, ids, delivery state and receipt evidence, and the answers
left in the account with the requests they are for. An answer that was not
sent and a secret answer stay in memory. Continuous typing is
saved at least every three seconds. Attachment changes trigger a save
immediately. All drafts and waiting messages share
a limit of 12 images and 8 MiB of base64 data. A pick over either limit
leaves earlier attachments in place and names the image that did not fit.
When space runs out, the phone first removes the oldest images of sessions
that a connected computer has not listed for a week, and only when that
makes enough room. A session that was closed or did not start keeps its
images that long. An image kept for less than a week stays, as do those of a
listed session and of a computer that is away or lists no sessions at all. If the session comes back, the message or draft says that its image
was removed.

Taking a message back moves its images to the draft. A message whose
images would exceed either limit stays on the computer. Removing an image
or confirmation that the agent took the message releases the outgoing
copy. The phone clears a session's outgoing images when its computer
reports archiving or pruning it. A draft that loses an image or a pending
pick this way asks for a decision before sending. A temporary gap in the list keeps
attachments intact. Older computers omit removal reports. The words
stay available and messages that lost images cannot go automatically.

### Messages left in the account

The account service can hold a message for a computer that is asleep, off
or out of reach. The computer collects it when it is back and
[gives it to the agent once](../integrated.md#messages-left-in-the-account),
whichever way it came first. This needs three things: the service offers
messages to the account, the computer says in the account's device list
that it collects them, and the words are at most 64 KiB once sealed. A
message with images also needs a service and a computer that say they take
those. With the words they may be 16 MiB and 24 parts once sealed. The phone's
[limit for attached images](#privacy) keeps a message under that. Any other
message goes only straight to the computer.

Send seals the message and signs it with the phone's device key, once. The
sealed copy is written to files on the phone and then sent. Every later
try sends the same bytes, also after the app was closed or the phone
restarted. The words themselves are kept with the
[drafts and untaken messages](#privacy). The phone also keeps with them that
a message goes straight to the computer, before it does. Where that can't be
saved, the message goes only by way of the account, and the phone tries
again to save it every two seconds while the computer is connected. Messages
written one after another are each sealed at once, also without internet. One
written behind a message that goes only straight to the computer is sealed
once that message has gone. A
lock right after Send does not stop a message that is already sealed. One not
sealed yet is sealed after the next unlock.

An image is sent in parts of up to 900 KiB, one after another. The message is
in the account once all of them are, and no computer is told of it before
that. Where the connection is lost, or the app is closed, the phone goes on
with the first part that is not there. Messages written later to the same
computer wait for it. A message whose images are not all there after
[3 days](#how-long-a-message-waits) ends as any other does.

One line under the message says how far it has come:

| Line | What it means |
| --- | --- |
| Sending | It is on the phone and on its way. |
| Sending, 1 of 2 images | The first of its two images is in the account. **Take back** ends the message there and stops the rest. |
| Waits for internet | It is on the phone. The system reports no network, or the account has been out of reach for five seconds. |
| Sent | The account has it. The phone is no longer needed. |
| Sent, waits for studio | The account has it, and the computer named is away. |
| On studio | The computer has it, and the agent has not read it. |
| Goes on to juniper | Its session moved to the computer named, and the message is on its way there. |
| No line | The agent has read it. |
| Taking back | The account or the computer has not yet answered whether it could be taken back. |
| Not known if it was stopped | It is being taken back, and the computer may have it: it was also sent there directly, or the account did not confirm that it ended. The computer has not said whether its agent gets it. |
| Not known if studio got it | It waited for 3 days. The computer may have it, sent there directly or through the account, and has not said so. |
| Claude had already read it | It was taken back too late and stays in the conversation. |

The line never goes back to an earlier one of Sending, Sent and On studio,
however the connection comes and goes. A message that
[goes on to another computer](#when-the-session-moved) starts again there. The
line stays on one row, and a long
computer name is cut short. “On studio” adds why the message waits where
the reason is not the running turn: “waits for your account” while the
computer can't ask the account about the phone, “closed to other devices”
where the computer no longer lets other devices open it, and “waits for
your answer” while a request is open. The last message in line offers
**Send now** while a turn runs and no request is open.

Until the line says Sent, the message may be only on the phone. On Android a
sealed one still goes [with the app closed](#with-the-app-closed-on-android), and
so it does [on an iPhone](#with-the-app-closed-on-an-iphone) unless the app was
swiped away in the app switcher.

Messages are left in the account in the order written, and each names the
one before it, so the agent gets them in that order. The phone tries until
the account answers, first after two seconds and then with growing pauses
up to a minute, and at once when it is back on a network or in front. While
the page is shown it asks every 20 seconds how the messages in the account
stand. A message the computer has written down but not yet collected still
counts as in the account, which may yet say that the computer refused it.

**Take back** ends a message that never left the phone at once, also without
internet. On an iPhone a sealed message may leave at any time, so it counts
as one that may have left. For any other it asks the account first. If the computer has not collected the
message, the account ends it. The words return to the composer at once if
the message never went to the computer directly. Otherwise the phone asks
the computer too, and the words return once the computer has said that no
agent gets the message, however it comes. The same holds where the account
does not confirm that the message ended, as where it asks for a newer Chord:
the line says “Not known if it was stopped” until the computer has answered.
The message stays until then,
also when the app is closed in between.

A message the account or the computer ends is marked in red:

| Line | What can be done |
| --- | --- |
| Not sent. It waited 3 days for studio. | **Put back in the composer** |
| Not sent. An image could not be read. | **Put back in the composer** |
| Not sent. This session was deleted on studio. | **Copy the message** or **Remove** |
| Not sent. studio was removed from your account. | **Copy the message** or **Remove** |
| studio was removed from your account. Chord can't tell whether Claude read this message. | **Copy the message** or **Remove** |
| Not sent. The session moved to juniper. | **Send it there** or **Remove**. **Copy the message** where the account does not list that computer. |

Where a computer is removed from the account while a message is on its way to
it, the message is said to be not sent only where neither the account nor the
computer may have had it. The computer may otherwise have collected it before
it was removed, and can no longer be asked.

An image could not be read where its sealed copy on the phone is damaged or
gone, or where the computer found it altered, missing or of a type no agent
takes. The phone says so of its own copy only once the account has answered
that the message is taken back. **Put back in the composer** brings back the
words and the images the phone still has. Where the phone lost its own copy of a
message and an image does not read in the sealed one, only the words come back.
The composer then says that the image is not on the phone, and sends the words
once the image was picked again or left out.

A message that ends on the phone, by **Remove** or because the computer
refused it, is taken back in the account too, so it does not arrive later.
After **Undo**, a message that may be in the account waits until the account
has answered that. If it ended the message, the words go out as a new
message. If the computer had already collected it, it is on the computer
like any other. Should the computer let go of it all the same, because it was
asked back, the words stay on the phone, marked as not taken.
Once the service knows that the phone signed out or was removed, every
message of the phone's that no computer has taken has ended: the account
gives them to no one. Where the phone signs out without reaching the
service, a computer can still collect those in the account, and one whose
request was already under way on Android, until they run out of time or the
phone is [removed from a desktop](#signing-out-on-the-phone).

#### How long a message waits

A message waits for 3 days from when it was written, in the account or on
the phone alone, as without internet. The account counts from when the
message reached it where the phone's clock was ahead. After that it goes to no
agent, and the phone says that it was not sent. The words stay in the
conversation until the user puts them back in the composer. Messages written
later go on without it. A message that waits only on the phone, as one the
account does not take, ends the same way.

Once a message has waited for 24 hours, a second row under it says when it is
dropped, such as “Dropped tomorrow at 14:20 if studio stays away”. The day is
today, tomorrow or a weekday, and the time is in the phone's own format.
Without internet the row ends in “if still offline”, and while the computer is
connected in “if studio doesn't take it”. A long name is cut short. The row
comes by itself while the conversation is open and when Chord is opened
again. A message that was not sent [notifies](#messages-not-sent) on Android.

A message the computer may have is never said to be dropped. This is one
that was also sent straight there without an answer, or one the account may
have had and does not take back. After 3 days its line says “Not known if
studio got it” until the computer is back. It is marked as not sent only once
the computer has said that it knows nothing of it. One the account may have is
marked so only once the account has answered that it ended. The account
remembers that for 30 days, and after that the computer is asked instead. One
that never left the phone is marked as not sent without asking.

### With the app closed on Android

Once a message or an answer is sealed, Chord asks Android to send it as soon as there is a
network. From the moment Android has stored that request, it does so with
the app open, closed or stopped by the system, and after the phone restarts,
once it has been unlocked for the first time. Where Android could not store
the request, Chord asks again when it next tries to send the message, looks
at how messages stand, or goes into the background. Where the account can't
be reached or takes no more for now, Android tries again after 30 seconds
and then with growing pauses, up to five hours. Android may hold such a later
try back for up to half an hour more, to run it along with other work, and
does the same after the app was ended in the middle of sending. Where the account said how
long to wait, at most an hour, neither this work nor the app asks it before
that. Until then nothing written
later to the same computer goes ahead of a message. An answer waits for
nothing written before it, and holds nothing up. Opening Chord tries at
once.

One run lasts up to 50 seconds. Images that need longer go on in the next
run, from the first part that is not there. On a connection too slow for one
part in that time, about 150 kbit/s, they wait for Chord to be opened.

This work sends the sealed files as they are. It opens no message, asks for no
unlock and uses no key or sign-in. It shows no notification itself. Where it
finds that no computer takes a message any more, it has Chord look at once
whether to [tell of it](#messages-not-sent). It stops for a
message the account has, one that was taken back, one no computer takes any
more, and when the phone leaves the account. A request already under way when
the phone signs out is not called back. A message taken back without
internet is taken back in the account the same way. Where the account takes
no messages, no such work is asked for.

Chord reads what the work was told when it opens, so the line under the
message says Sent from the start. The app and the work may both send a
message. The account keeps it once, since both send the same bytes under the
same id. A message taken back while it is being sent is either ended by the
account or already collected by the computer, never both.

What waits for Chord to be opened:

- a message not sealed yet, as behind one that goes only straight to the
  computer or after a lock;
- a message whose app was stopped in the instant between sealing it and
  Android having stored the request, unless a later request sends it too;
- with notifications off, why the computer refused a message and that one ran
  out of time;
- every message after **Force stop** in Android's settings, which stops all
  of an app's work until the app is opened, a notification of a message that
  ran out of time included.

Android may also hold the work back while the battery saver is on or for an
app that is rarely used.

### With the app closed on an iPhone

Once a message or an answer is sealed, Chord gives it to iOS as an upload,
and sends it itself too while it is open. iOS goes on with its uploads while
the iPhone is locked, another app is in front or iOS ended Chord to free
memory. When they are done, it wakes Chord or starts it again for about half a
minute. In that time Chord reads what the account answered, sends the images
the account asks for, and gives iOS what is left. An upload given to iOS
while Chord is off the screen may wait a minute or more, as iOS sees fit, so
Chord sends images itself as well while it is awake.

A message written behind one that is not in the account yet is not given to
iOS. Once Chord knows that the one before is there, it gives it the next time
it looks at what waits: when iOS tells of an upload that ended, when Chord
opens or leaves the screen, and when another message is sealed. With the app
closed, only iOS waking Chord leads to that.

What failed is given to iOS again before Chord makes a try of its own, to
start after 30 seconds. The pause doubles with each failure up to an hour, as
long as the same run of the app lasts. An app that iOS ended counts from the
beginning when it starts again, and gives iOS all that waits to be sent at
once. Where the account said how long to wait, the upload is set to wait that
long. iOS may start any of them later than asked.

As on Android, this opens no message and uses no key, sign-in or unlock, and
the account keeps a message once however often it arrives. The sealed files can
be read from the first unlock after a restart, so they can leave while the
iPhone is locked. An address for an image that ran out of time is replaced by
asking the account again. An answer that came from another address than the
one asked, or that is about another message, is not believed. When the phone
leaves the account, iOS is told to drop the uploads before their files are
deleted. One already under way may still arrive, and what is answered then
is not kept.

iOS does not say whether an upload has left. A message given to it is
therefore taken back in the account, also when it was written without
internet: the line says “Taking back” until the account can be reached.

What waits for Chord to be opened:

- every message that has not left when Chord is swiped away in the app
  switcher, since iOS then drops its uploads and starts none until it is
  opened;
- a message not sealed yet, as behind one that goes only straight to the
  computer or after a lock;
- a message whose app was stopped in the instant between sealing it and
  iOS having taken the upload, unless iOS wakes Chord for another.

### When the session moved

A message in the account is sealed for one computer, so another can't
collect it. Where its session moves before the message was collected, the
computer the session left refuses it and says which computer the session went
to. From then on no agent there gets the message, also if it was sent
straight to that computer. The phone then sends the same words to the new
computer as a new message, which keeps the time they were written.

The words go on by themselves only to a computer that the account lists with
a verified certificate and that collects messages, and images where the
message has any. Several go on in the order
written. One waits for those written before it, for ten minutes at most.
While the account can't be reached or the phone is locked, they wait. Where
the session moved again meanwhile they follow it, five times at most. A new
message written at the new computer goes before an older one that still waits
for the computer the session left to refuse it, since new messages do not
wait for a computer that is away. A message sent on to a computer that is
connected but does not list the session yet waits for it, and can be taken
back, until that computer has been connected for ten minutes without listing
it.

The phone saves that the new message takes the place of the old one before it
seals or sends the new one, and tries until that is saved. The new message
has its id from the moment the phone reads the refusal, and its sealed copy
names the message before it. An app that ends at any point therefore finds
the words as one message when it opens, and sends them once.

**Take back** returns the words to the composer. Until the new message has
left the phone it does so at once, since no computer has them.

The words stay on the phone, marked as not sent, where the computer did not
say where the session went, or where the new computer is not in the account
or does not collect messages. The line names the computer the session is on
where the phone knows it. **Send it there** sends the words to it, straight
to the computer if it does not collect messages. **Copy the message** takes
its place where the account does not list that computer.

A computer that says it refused a message does not say why. The phone asks
the account before it marks such a message, since the reason is sealed there
for the phone. Where the reason is sealed with a newer key of the account
than the phone has, the phone takes up the newer keys first. Until it can,
the message stays as it is and the phone asks again later. The reason is
sealed with the account's key and not signed by the computer, so another
device of the account could name a different computer, but only one whose
certificate the phone verifies.

## Images in earlier messages

Messages sent from a phone or a computer use the same harness records.
Claude Code keeps base64 image blocks and Codex keeps image data URLs.
An ACP agent can replay inline images with the user's words. Antigravity's
text record has no image data. A file path or a web address in a message
does not supply a picture. History keeps images up to 4 MiB of base64
data each. The computer makes thumbnails for PNG, JPEG, GIF and WebP
images up to 24 megapixels and 16,384 pixels on either side.

The phone reserves space from the dimensions in the history. An image
that comes into view asks for a JPEG thumbnail up to 320 pixels on its
long side. Tap to open the full image, pinch to zoom, and drag to pan.
Back or the close button returns to the thread. A missing image says
so in its place. A picture over the limits, or one the computer cannot
decode, says that it can’t be shown and is not asked for again. An
interrupted read retries while the picture is in view.

The computer supplies a picture id derived from the message reference
and image contents. A request carries that id, a session token, the
choice of thumbnail or full image, and an offset. The computer looks up
the session among the conversations it holds and finds the image in
that conversation's history. For a picture from a linked conversation
the phone also sends the scope in its reference. The computer checks
that the scope still belongs to the row and uses the row’s account.
A continuation belongs to the same connection
and session. The phone asks for one part at a time, each at most 32 KiB
of base64 data. Conversation events and replies go ahead of queued image
parts. A computer without picture ids uses the whole-image read. An older
phone can still use the message reference.

The phone caches up to 32 thumbnails and full images together, within
6 MiB before sealing. A cache hit works offline. Other images wait for
the computer to return. [Privacy](#privacy) describes how the app protects
and clears these copies.

## Presented files

When an agent presents files, a card in the conversation shows up to two
previews, the caption and the kind or count. Tap it to open the files.
Use **Media** in the conversation’s menu to see the latest presentations
first. A row from another day includes the date. An older computer needs
an update to show Media.

Cards and **Media** show the top of an HTML page at reduced size. The
phone draws only nearby previews, with scripts and network access off.
Embedded pictures can appear, including a film’s poster. The preview
does not fetch files from the page’s folder. Tap the card to interact
with the page or load those files.

Markdown previews use the app’s colours. The same colours appear behind
a short excerpt or file name when the phone cannot draw a page, such
as one that needs a script to fill it in.

Unlocking returns to the open file, even when the phone had to restart
Chord. The viewer remembers the file number, reading position and zoom.
Back returns to the conversation, or to **Media** when you opened the
file there. A refresh of either list leaves the viewer open. When a file
cannot be read, the viewer says so and stays open. Tapping a notification
opens its destination instead.

When the computer has been removed from your account, or the session is
gone from it, the viewer and **Media** say so and offer **Go to
sessions**. A file that ended the app before it could be shown again is
left closed at the next start, and Chord opens the session or **Media**
under it.

The phone also remembers open sheets, Settings pages and where you were
writing a draft. A sheet or a menu comes back only after a lock or a
restart. One that a question takes the place of, or whose session leaves
the list, stays closed. For half a second after a question has gone from
the screen, only the bar at the top takes taps, so a quick second tap
does not press what took its place. Nothing takes taps for the same half
second after an unlock, or as **New session** or its list of folders comes
up. The same holds when that list changes to another place, reports a
folder it could not open or closes its **In** sheet, and when a sheet that
asks for a yes comes up or goes away.

It keeps identifiers and positions in the web view. Opening something
else is written at once, and a position at least every 300 milliseconds
while you scroll or zoom and before the app is hidden or locked.
It reads the file again from the saved copy or the computer and the draft
from [sealed storage](#privacy). Signing out or removing the screen lock
clears the remembered place.

The phone keeps up to 64 previews in memory per open conversation,
totalling at most 6 MiB of base64 data. Opening a file pauses background
previews until the viewer closes. When neither a preview nor a saved
copy of an image or a page is available, the viewer asks for a preview
first, except for SVGs and files that fit in one part.

An image or a page opens on its preview. The preview lies where the file
will be, and the file takes its place once it is drawn. A page’s preview
has the layout of the page, with a film as its poster. None of the
page’s scripts run in it and it takes no taps. A file without a preview
opens on its name.

A line under the title bar shows how much of the file has arrived. After
a second the amount appears too, such as “1.9 of 2.9 MB”. A file saved
on the phone opens without either. When the connection drops, the
preview dims and the viewer says which computer it is waiting for and
how much is here. The rest follows when the computer is back. Screen
readers hear when a file that takes a moment begins to open and when it
is open.

Online, the phone waits up to half a second for a saved copy before
reading from the computer. A saved copy that arrives later can still
finish the read when its digest matches. A stalled check leaves a saved
copy on screen. Each part has a 15 second deadline. While a file is
open, the phone keeps its received parts in memory. It retries an
interrupted read once and resumes on reconnect or return to the app.
A changed file starts again at the first byte. Without a saved copy,
a failed read offers **Try again**, which uses 24 KiB parts after a stall.
Changing files stops the wait immediately.

A card takes the place of the step the computer identifies. When the
call id is unknown the phone matches successful calls by caption and
ordered file names, using times and order for repeated matches.
An unmatched card appears by time, outside folded work and subagent
runs. During a live turn it appears inside the running answer, using
the same clock as the messages even after unlocking the phone.

While earlier messages remain to load, cards older than the loaded
conversation wait for their part. The last part reveals any remaining
cards, including those from previous conversations. When a step turns
up later, the same card takes its place.

A [notification](#phone-notifications) about a presentation opens the
viewer directly. The question sits below the file. Nothing is selected
until you choose an answer. You can also write your own answer where the
question allows it. Scroll inside the question to see more choices or
questions. Pull the handle down or press **Collapse answer** to leave one
line. Pull up or press **Answer** to expand it. The handle also takes the
up and down arrow keys.

**Send** and **Skip** return to the end of the conversation. Closing the
viewer leaves the question open. Tap the card to answer beside the file
again. A question answered elsewhere disappears when the phone catches
up. The viewer stays open. For a finished turn the sheet shows the
agent’s closing words and a message field. The reply goes through the
same outbox as a message written in the conversation. The sheet closes
when someone replies or another turn starts. Opening the card again
then shows just the file.

While you type, the first line of the question stays above the field.
A failed read of the card offers **Try again** in the viewer. A session
missing from the connected computer’s list has five seconds to return.
After that, the conversation says the session is gone. A session now
running in a terminal points you to the desktop.

When the computer is unreachable, the viewer opens a saved copy if
there is one. The sheet says whether the phone is offline, the computer
is asleep or the connection needs attention. You can still answer a
question on screen under the [usual rules for answers](#answers-during-reconnection).
A secret answer needs a connection to the computer.

Swipe sideways or use the dots to change files. The header shows the
caption or, without a caption, the current file’s name. Screen readers
can read the current filename with the file count. Press a long title
to read it in full. Pinch an image or diagram to zoom and drag to move
around. Tap an image or diagram in a document to open it the same way.
Back returns to the reading position. Close or go back to return to the conversation
or the Media list. A line identifies a file that has changed since the
agent presented it.

The phone shows very deeply nested Markdown and documents over 524,288
text units (UTF-16) as plain text. Links to headings scroll within the
document. Web and email links open in the phone’s browser and mail app.
The phone draws Mermaid diagrams on their
own and inside Markdown. The diagram renderer runs in a sandbox without
network access and returns an image. The phone never fetches a document’s
web images. For a relative image the phone shows the image’s description
until the computer supplies the file or a saved copy opens. The description
stays if the computer refuses the image and there is no saved copy.

HTML pages open at the phone’s width. Wider pages shrink to fit and
short, wide pages sit near the middle of the viewer. Pinch around the
part you want to see, then drag to pan. At the fitted size a sideways
swipe changes files, from a button or a link too. Fields and areas that
scroll sideways keep their drags.
A page can reserve a drag for its own controls and handle its own
links. Section links scroll within the page. A fragment can also
switch views without adding a Back step. Other unhandled links show
a message and leave the page open.
Turning the phone fits the page again. A swipe moves the page with
your finger. During a swipe the next page shows a short excerpt when
available, without running another page.

The phone asks the computer for local images, stylesheets and fonts as
they are needed, including those named by a stylesheet or added by a
script. An image can show its alt text while it waits. Larger images
can also show a faint background. CSS backgrounds, SVG images and
video posters stay blank while they wait. A missing image keeps its
alt text. A line below the page reports files that could not load.

In an open HTML page, tap Play to load a local film or sound. The page
can also request it with `play()`, `load()` or `autoplay`. A `preload`
hint alone leaves the file on the computer. For a list of sources the
phone asks for the first whose declared type it can play, accepting a
source without a type. The player shows progress or an error, including
when an older computer refuses the file. When the page places its own
button over the player, progress and errors appear above the button.
A failure with no visible place to show it counts in the line below
the page.

For local media the page’s error handler can supply a fallback after
the transfer fails. Network addresses stay blocked. The browser reports
the error to the page and the phone counts the failure below it.

The Play button takes its name from the player’s label or title.
Pressing it moves keyboard focus to the player. Screen readers announce
the start and outcome of the transfer. Pausing during the transfer
prevents playback on arrival, including for a player with autoplay.
A time fragment such as `#t=12` starts playback at that point.

Images, stylesheets and fonts go first. Opening another file interrupts
the transfer. After a connection loss the phone resumes from the first
missing part. Once the whole file arrives the player can seek within it.
Playback follows the phone’s format and autoplay rules. The player
releases its local URL when the source changes or the player disappears.
Closing the page stops the transfer. Media embedded in the HTML itself
needs no separate transfer.

Large pictures pause to let small ones through. While the page is open,
the phone keeps the parts it has read. When the connection returns,
it asks for missing files, resumes paused reads and then checks finished
files. A changed file starts again at the first byte.

Pages use the browser’s own layout, SVG, canvas and event handling.
External scripts do not load. Closing the viewer removes the frame.
A loop or excessive memory use can freeze or stop the app. Force quit
it if necessary. A separate record marks a page running scripts while
it is visible. Hiding or closing the viewer clears that mark. If the app
stops with the mark in place, the page opens with scripts off.
Choose **Run scripts** to
try again. With scripts off the page shows only static markup, without
folder files or the viewer’s zoom gestures. [Privacy](#privacy) describes
what scripts can access.

For video, sound, PDF and other unsupported files presented on their own
the card says **Open on the computer**.

The phone keeps up to 32 opened files, including images in Markdown
and a page’s images, stylesheets and fonts. Films and sounds loaded by
a page stay out of this cache.
The limit is 24 MiB after base64 encoding and before sealing. Opening a
saved file shows it immediately and checks for changes when connected.
The phone checks a document before asking the computer for its images.
The phone groups writes to the sealed file. A document or page and its
resources occupy at most 16 slots together. The phone keeps the document
or page ahead of its resources when making room. A saved page can open
with missing files after eviction. Otherwise the least recently opened file
goes first.
Looking at previews leaves this order alone. If the computer is asleep,
a file without a saved copy opens when the computer returns.
[Privacy](#privacy) describes how these copies are protected and removed.

### Browser pages

A **Page** card shows a picture and the address of a page the agent
chose to present. Opening a tab for the agent’s own checks creates no
card. You can reopen a card from **Media**.

On a Mac, **Streaming from** names the computer drawing the page.
The phone shows the agent’s tab, including unsaved changes, and follows
it as it navigates. A tab visible on the Mac fits the width of the phone.
A hidden tab takes the phone’s width. A session running on another
computer gets the saved picture only. The heading shows the host and
page title. Swipe vertically to scroll, or pinch to zoom and drag to pan.
The first phone watching controls the scroll. Other phones can watch
until the first one leaves. The phone sends no clicks or typing. Closing the viewer, locking the
phone or losing the connection ends the stream.

A direct connection can show frequent changes. On the relay the Mac
sends at most one new picture a second. On ordinary pages you can scroll
within a taller picture while the next one arrives. At its edge the
phone waits for the computer unless it has reached the bottom. Fixed
or sticky elements, heights tied to the screen and nested scrolling
areas can require the Mac to handle the whole scroll. Chord stops trying
a taller picture after two layout changes on the loaded page. Updating
the address while scrolling does not restart those attempts. Chord
reduces the picture width to fit the relay limit. When even the narrowest
tall picture is too large, Chord sends a single viewport instead.

When the Mac’s display sleeps or its window is unavailable, the phone
marks the page paused. The last picture stays on screen when the tab
closes or capture fails. A persistent failure offers **Try again**. Reopening a closed page shows the picture saved when the
agent presented it. Computers without live viewing show that picture
with the time it was taken.

### How the computer supplies presentations

A computer advertising `phonePresentations` keeps the latest 128 calls to
`present` and up to 128 distinct Media rows for each session token.
The computer starts recording calls when it supports this capability.
Calls kept only in a desktop window are absent. The account stores
neither these records nor the files. Replies travel over the same
end-to-end encrypted connection as pictures in messages.

Cards stay on the computer that recorded them. Moving a session to
another machine leaves its earlier cards behind. Permanently removing
a session from this computer removes its journal along with its notes.
When a window first reports its sessions, the computer sweeps journals
unused for 30 days that belong to neither a reported nor a saved session.
A damaged journal starts afresh. Journal failures leave desktop presenting
and conversation history available.

A paired phone requests descriptions by including `heldToken` and
`can: ["phonePresentations"]` in `integrated_history`. The reply includes
`presentations` in call order. Each call has a stable `id`, a nullable
`caption` of up to 512 characters, `at` in Unix milliseconds and `files`
in presentation order. Each file has its zero-based `index`, base `name`,
`size` in bytes at presentation and `kind`. The kinds are `image`,
`document` for Markdown, `diagram` for Mermaid, `page` for HTML and
`unsupported` for files such as PDFs that need the computer. These
descriptions contain no file locations. Raw tool steps in history and
live events keep their inputs, which can include paths.

A browser card is an image presentation with a `browser` field giving
the host and port. A paired phone asks for `phone_browser` with the
session token, presentation id, visit number, width, height and vertical
distance `dy`. Setting `stop` ends that visit. The computer checks the
session and presentation on every request. It sends changed JPEGs as
low priority replies on the encrypted connection. One newer picture can
replace one waiting for a request. Live pictures stay in memory.

A computer advertising `phonePresentationEvents` includes the harness
tool call id in `call`, or null when unavailable. After reading history
a paired phone sends `phone_presentation_follow` with the session
`token`, `follow` set to true and the last known journal id in `after`.
The computer subscribes the phone before returning the newer rows.
An empty or expired cursor returns all retained calls. Each new journal entry
sends one `phone_presentation` event with the token and the same
description in `row`. Only connections following that session receive
it. Following another session replaces the subscription. Setting
`follow` to false or disconnecting ends it. These events stay out of
replay. After a successful replay the phone renews the subscription
with its last journal id without reading conversation history again.
A failed subscription leaves the connection open. The phone can still
ask for the journal directly.

A history part repeats up to 32 KiB of the latest descriptions so that
the conversation has room in the reply. Join them by id. When
`earlierPresentations` is true, `phone_presentations` with `token` and
`history` set to true returns all retained calls in order. With just
`token` it returns the [Media list](layout.md) newest first. The latest
call for each set of files wins regardless of order. Files known to be
gone with no kept copy drop out, leaving the other indices unchanged.
Empty rows drop out too.

`phone_presented_file` takes `token`, `id`, `index` and a byte `offset`
starting at zero. To load an image for a Markdown document or HTML page,
use the same `index` and include the image's decoded relative `path`.
The image must be in the same folder or a subfolder. Only HTML pages
can also load stylesheets, fonts, films and sounds this way. Film types
are MP4, M4V, WebM, MOV and OGV. Sound types are MP3, M4A, WAV, OGG,
OGA and FLAC.

For an image preview the phone requests offset zero with `preview: true`
and omits `path` and `knownDigest`. The computer returns a single JPEG
part up to 320 pixels on its longest side. It decodes PNG, JPEG, GIF and
WebP within a 24 million pixel limit and the conversation picture
decoder’s memory limits. The request waits up to three seconds for the
decoder. A worker still finishing holds the single preview slot until
it exits. Other image formats can still open in the viewer.

An HTML preview uses the same request and returns one part of
`text/html` up to 24 KiB. For larger pages the computer drops large
embedded media and fonts, tries to shrink up to four large embedded
pictures within the same decoder limits and keeps the beginning of the
page. A shrunk picture keeps the dimensions of the original, so the
page’s layout stays the same. The digest and byte count describe the preview. Opening the page
requests the full file. When an older computer refuses page previews,
the phone can still read a page up to 1 MiB for the card.

The computer applies the desktop page rules without **Load anyhow**.
It refuses percent escapes, hidden names, absolute paths, parent steps,
symlinks anywhere on the path and anything other than a regular file.
It checks the paired phone, the held conversation and its presentation
on every part. A terminal or a chat cannot supply files. Windows name
restrictions apply only on Windows. Alternate spellings work when the
file system resolves them to the same file in that folder without
following links.

Opening an earlier presentation reads the file as it is now. When the
original is gone, all cards for that path use its newest kept copy.
Each reply gives `mime`, the starting byte `start`, the current version's
byte count `total` and `changed`. For a presented file, `changed` compares
the contents with the version presented. A matching kept copy counts
as unchanged. When the original digest is unavailable, the computer
compares size and modification time. For a resource loaded by a document or
page, the computer checks whether its modification time is later than
the presentation or the time the copy was kept.
Rebuilding identical contents can mark a resource as changed, and a
build that preserves timestamps can hide an edit from this flag.

The first reply includes `digest`, the SHA-256 of the entire file encoded
as URL-safe base64 without padding. A phone can open its saved copy and
send that copy's digest as `knownDigest` at offset zero. A match returns
`unchanged: true` without `data` and ends the read. Both `changed` and
`unchanged` can be true when the phone already has the edited version.

By default each part carries base64 `data`. All parts come from the
version read when the file was opened, even when it is edited between
parts. When the opening reply includes a `snapshot`, a phone can echo
it to read aligned offsets in any order on the same connection. The
snapshot belongs to that device, conversation, presentation, file and
resource path. Replacing the file invalidates its snapshot. Without a
snapshot on either side, ask for the next byte after the decoded data
on the same connection.

The phone starts with two requests in flight after the opening reply.
It grows to four while replies stay quick and cuts back to two when they
slow down. It counts bytes received across gaps and checks the SHA-256
of the assembled file before displaying or saving it.

To resume a file or resource, send the first missing nonzero
`offset` and the opening digest as `knownDigest`. Include `path` only
for a resource. The computer opens the file again with the same checks
and size allowance. It returns
the current digest and data starting at that offset when the digest
matches and the offset is inside the file. Otherwise it starts at zero.
Older computers refuse a digest at a nonzero offset. The phone then
starts a new read at zero.

Parts hold up to 24 KiB before encoding. A computer advertising
`phonePresentedLargeParts` accepts `large: true` on each request for a
full file or resource. Each data reply then includes `large: true` and
holds up to 96 KiB before encoding. Previews keep the smaller limit.

When the computer advertises `phonePresentedUtf8`, the phone also asks
for `utf8: true` on large reads of a presented file. For HTML, a reply
can carry the original text in `utf8` in place of `data`. This lets a
96 KiB part fit in one frame on both the relay and a direct connection.
A part that cuts through a character, contains invalid UTF-8 or needs
too many JSON escapes uses base64. Offsets, progress and the digest
always refer to the original bytes.

The computer sends up to 16 ordinary lines before taking the next
waiting picture or presented file reply. A connection can have two
active presentation reads, two queued snapshot requests and one
buffered file. Starting at offset zero
or resuming with a digest replaces that connection's unfinished file.
The computer reserves up to four slots per device, dropping the least
recently used unfinished file
first. Closing a connection or leaving a transfer idle for 30 seconds
releases its buffered bytes.

Each file can hold up to 8 MiB. A Markdown document can load up to
64 images totalling 16 MiB. An HTML page has the same allowance shared
among images, stylesheets and fonts, and a separate allowance of 64
films and sounds totalling 32 MiB.

The phone accepts up to 64 player requests per opening. It holds up to
16 MiB of films and sounds at once, including the file being loaded.
Removing a player or changing its source frees its share. The phone
receives up to 32 MiB per opening, including parts of cancelled transfers
and repeated parts. Releasing a file leaves this count unchanged.
A player reports whether the file or the page exceeds its limit.

The computer buffers the whole file. For an 8 MiB file the phone assembles
about 10.7 MiB of base64 before decoding and checking the bytes. It passes
the buffer to the frame, which makes a blob for playback. Larger files
would increase peak memory on both devices. Over the relay, media
shares the computer’s [409,600 bytes per second](remote.md#letting-other-machines-open-the-desktop)
with other traffic. Retrying a part uses that allowance again.

On the computer each allowance follows the presentation across
connections and starts over on each opening of the
document or page, including a page resume or cache hit. Preview
requests leave the allowance alone.
The computer counts each resource name once at its current size,
including on a cache check. Removing a resource frees its space and slot.

## Commands offered by the agent

A computer that advertises `phoneCommands` in its greeting lets every paired
phone run a command from the current conversation. [A sheet](#running-one-from-the-conversation)
shows the whole command, computer and folder first. The command runs as you
and the agent gets the result [as on the desktop](../integrated.md#commands-the-user-runs).
The phone can stop a running command or take back one still waiting,
including one started on the desktop. Stopping cannot undo work already done.

Only a finished reply that the harness identifies as the main model's
own text can offer a command. A live offer waits for the turn to finish
successfully. A reply marked as cut short, cancelled or refused offers
nothing while that run is live. Harness notices, errors, plans, thinking,
tool output, subagents and earlier conversations supply no offers.

An offer is a code span or one line of a code block beginning with `! `.
The last line of a fenced block needs a closing fence. An indented block
at the end of a reply needs confirmation from the harness that the reply
finished normally.

During a run, saved offers come only from before the run began. A live
reply hides its saved copy even when the live reply offers nothing. For
ACP conversations without a local transcript, the computer uses the
replay received when opening the session. Only text from that session
counts. ACP replay omits the outcome of each turn. After a run ends,
a complete command from a cancelled, limited or failed reply can appear
again in the saved conversation.

Going back clears live offers. Only replies still in the saved
conversation can supply earlier offers, under the login the session
resumes with.

The session snapshot sets `phoneCommands` to true when the harness accepts
command results. This includes Claude Code, Codex and ACP harnesses.
Without saved history, only offers in the live run are available. Older
computers and phones without these calls can still exchange messages.

The phone and computer must agree on the exact text. The computer leaves
out multiline spans, controls including tabs, invisible formatting and
direction marks, spaces other than ordinary spaces, blank braille cells
and commands over 8,192 UTF-8 bytes. It skips image descriptions and
discards a block that could have been cut by the history limit. The list
keeps the newest offers up to 1,024 lines or 256 KiB of block ids and
command text. The phone must display the
whole line as plain text in left-to-right character order, preserving spaces.
It cannot send a command line or mark a message as offered.

### Running one from the conversation

Each offered command has a round mark after it. A tap within 24 pixels of
a mark counts as a tap on the nearest one, except on a link or another
button. The mark opens a sheet and runs nothing. A command the computer
does not offer has no mark, and neither has any command where the
computer does not advertise `phoneCommands`.

The sheet names the computer and shows the whole command, wrapped, with
the folder it runs in. Characters that are not drawn, or that change the
order of others, show as their number. **Run** takes a press half a second
after the sheet opens or anything on it changes. Where the command is
taller than its box, the button reads **Scroll to the end** until all of it
has been in sight. Cancel, Back, Escape and a tap outside close only the
sheet. It stays through a lock of the app and has to be pressed again.

What runs is what the sheet shows. If the folder or the offer changes
while it is open, the sheet says so and the button reads **Look again**.
That shows the command as it is offered now, to be pressed anew. The sheet
also says when the session is limited to reading or planning, which does
not hold the command, and when the same command is already running or
waiting.

While the computer is asleep or away the marks stay, and the sheet says
why nothing can run. For this the phone keeps the latest offers of the
session, up to 32 KiB, sealed with the [drafts](#outgoing-messages).
Signing out clears them, with the runs started from the phone. They are
also cleared when the computer reports that the session was removed, when
an account listing no longer has the computer, and when the computer stops
advertising the support. A computer that is only away clears nothing.

Commands that did not run are cleared with a removed session or computer.
A run whose end is not known is kept until it is known, or for 30 days.

A command that was started has a row in the conversation:

| The row says | Meaning |
| --- | --- |
| Starting the session | The computer resumes the session before the command runs. |
| Waiting for the agent to finish what it is doing | It starts after the turn. **Take back** removes it. |
| Running | The output shows as it comes. **Stop** ends the command. |
| Running, nothing new for 1 min | The phone has heard no output for that long. If the command waits for somebody, that is on the computer. |
| Was running when the computer went away | Its state is read again once the computer is back. |
| Asking the computer | The computer has the command. The phone is asking how it stands and asks again until it hears. |
| The computer got this | The computer has the command, and the conversation does not show it yet. If the computer is away, the phone asks how the command stands once it is back. |
| Not known if it started | The reply was lost. The phone [asks the computer](#checking-a-run) and sends nothing again. |
| Not run | The reason follows. The command stays until **Remove**, or until the same command is run again. |
| The computer can't tell whether it ran | It may have run. Check before running it again. |

**Run again** opens the sheet for a new run where another try can help and
the command is still offered. While it is not known whether a command
started, the same command cannot be run again from this phone.

### Checking a run

The phone calls `phone_command_offers` for the session it follows. The
computer supplies the folder and a separate id for each offer. The phone
saves a fresh request UUID, then calls `phone_command_run` with that UUID,
the offer id and the folder shown. The computer checks the paired device,
held session, conversation, folder and offer. It can resume an idle
session from its records before checking again. A sheet for a run that
ended cannot start a new one.

When a waiting command reaches the front, the computer asks the account
whether the phone still has access. A refusal or no answer drops the
command. The computer checks the session, folder and offer again before
launch. A changed transcript invalidates a waiting command from that
record. A command taken back while the check is underway cannot start.

One offer id authorizes one run across all devices. A deliberate repeat
needs a fresh offer and a new request id. The computer reserves the
request on disk before running anything. Its local record includes the
device, session, conversation, time, exact user command and state. It keeps
up to 4,096 receipts per phone. They expire after 30 days and leave the
disk on the next successful access to the record. Removing a phone
clears its lookups of requests that never arrived and keeps its run
records. A full record blocks new runs from that phone. An unreadable
record blocks all new phone runs.

A command never waits in the account or on the phone for a connection.
After losing the reply, call `phone_command_state` on the original computer
with the saved request id. Only the requesting phone can read the receipt.
A lookup closes an unseen request or one still being checked as `notRun`,
so a late delivery cannot run. For `notRun`, the reason tells the phone
what happened.

| Reason | Meaning |
| --- | --- |
| No reason | The request never arrived before the lookup. |
| `cancelled` | The lookup closed a request still being checked. |
| `withdrawn` | The user took back the waiting command. |
| `offer` | The computer could no longer verify the line in the conversation. |
| `folder` | The working folder changed or could not be verified. |
| `session` | The session changed or could not accept the command. |
| `restart` | The computer restarted Chord after issuing the offer. |
| `spent` | A request already used the offer id, possibly on another phone. |
| `expired` | The offer expired. |
| `removed` | The phone no longer has access. |
| `account` | The computer could not confirm access with the account. |

Other answers are `queued`, `running`, `ended` and `unknown`. The computer
retries a failed status write on the next access to that receipt. After
a restart it may know only that it reserved the run. Check what happened
before deciding to run the command again. Any new attempt needs a new
review and request id.

## Composer controls

The composer stays inside the conversation card. Its paperclip picks images;
its permission pill shows the harness's mode, and its ellipsis opens the
composer controls. Model, effort and context details are in that sheet.
Every control has a touch target of at least 48 pixels.

The picker and the images it reads stay with the draft that opened it,
even through a lock or a switch to another conversation. Signing out
discards the pick. Send waits for the picker and for the images to load.
Cancelling leaves the draft alone. Each image shows a thumbnail and is
scaled before sending.

When an image cannot be read or takes longer than 30 seconds to prepare,
the composer names it and asks the writer to pick again or continue
without it. The same choice appears one second after a return
without a result or cancellation. A photo that arrives before the writer
chooses either option attaches and clears the warning. A draft saved while
the picker is open or an image is loading records that it needs an image.
After a restart the composer offers the same choice for the interrupted
pick. Images that finished loading stay attached.

Permission modes use the harness's names and descriptions. Changing one asks
for confirmation on the phone. A reading-only hold stays on when the
permission mode changes; its role or team is managed on the desktop.

Open **Composer controls** and choose **Commands and skills**. Search by
name or description. Picking a command inserts it before the draft.
Tap **Send** to run it.

Choose **Compact**, then **Compact conversation** or **Compact after this
turn** to ask the machine to summarise the conversation. You can also
send `/compact` when compaction is available. Words after the command
stay in the draft. **Context** shows the latest reported token counts.

A session without a process shows its last known settings and disables
changes until it starts again. Machines that do not advertise phone composer
support disable permission changes and compact.

The phone can change a followed run's permission mode in addition to its
model and effort. It can also request compaction of that run. It cannot
supply another run's identity, compaction instructions, reading-only changes,
or harness-specific settings through those requests. [Starting a session](#start-a-session)
uses a separate request. The phone has no terminal or file browser.

File-backed transcript reads are reused for five seconds when the file's
path, size, modification time and creation time agree. At most eight reads
and 64 MiB of serialized history are retained. The parsing work runs without
the cache lock. Changes to a file invalidate its retained read.

Cache binding admits outgoing words before requesting a key. The history
worker reads the existing outgoing key, retries transient failures and
never creates a key after account removal. No keychain read is needed while
holding the app or pairing state lock. Streamed text is saved at most once
every three seconds, at a turn's end and when the page is hidden or closed.

## Phone notifications

Settings › This phone › Notifications appears when the account service
offers notifications. Turn on notifications asks for permission on iPhone
and on Android 13 and later. Questions, permissions and finished turns start
on. Android has a channel for each kind. Open system settings takes you
to the blocked channel or to the app's notification settings when Android
blocks the whole app. [Messages not sent](#messages-not-sent) have a channel
and no switch in Chord. On iPhone, Open Settings leads to one switch for
Chord. Choose the kinds of alerts in Chord itself.

In a conversation an agent can [leave a question at turn end](sessions.md#what-a-row-says).
With Questions on, that turn sends one question alert with the line when
details are shown. With Questions off and Finished turns on, it sends a
finished turn alert instead. Either opens the session. A question held
back by quiet time can alert you when the agent asks again. Once sent,
the alert counts until you write again, even when the question changes.
A session another agent started asks its starter. Quick chats stay on
the desktop.

For conversations on this computer and on other machines, a turn driven
entirely by Chord or another session sends no Finished alert. In a
terminal, a prompt reported when background work finishes can still
lead to a Finished alert. The agent's row line sends no phone alert.

Switching off a machine silences all its projects and keeps their settings.
The phone lists projects by the folders each computer reports. Choices belong
to this phone. They take effect locally and sync as an encrypted record
identified by the phone's device id. Each field merges independently.
The [host](#host-notifications) reads those records to decide which events
to create. After opening an event, the phone checks its own choices again.

On Android, delivery needs a build configured for Firebase Cloud Messaging,
Google Play services and an account service that can send to that build.
With Android permission and notifications on, the phone registers its
push address with the account service. It renews the registration when
the address changes and schedules a refresh before the service's deadline.
Turning notifications off, blocking them in Android or signing out removes
the registration. An offline sign-out can require
[removing the phone from a desktop](#signing-out-on-the-phone).

On iPhone, Chord checks permission on each return. With permission and
notifications on, it asks Apple for an address and registers it with the
account service in the environment the app was signed for. Blocking alerts
in Settings takes effect at once. Chord checks that switch on return.
Turning notifications off in Chord or signing out asks iOS to stop
delivery and clears delivered alerts even when the phone is offline.

Removing the address from the account needs a connection. Chord retries
an opt-out while the phone remains paired. After an offline sign-out,
pairing the same iPhone again can give it the same address. To stop the
old account’s alerts for certain, [remove the old phone from a
computer](#signing-out-on-the-phone).

The Android push carries an event id. The iPhone push also carries the
fixed words “A session needs you”. Apple can display the alert while
Chord is closed. Even on an unlocked iPhone, the alert gives no details
of the session. An alert answered elsewhere can stay until Chord runs
and reaches the account. Chord checks again at longer intervals while
the same alerts remain or the account cannot be reached.

Chord fetches and decrypts the details
on the phone. The lock screen shows only “A session needs you”.
On an unlocked Android phone an alert can say “Claude asks about
2 mockups” with the question underneath. Turn off **Show details while
unlocked** to show only who asks. Finished turns then say “Finished”.
Neither alert shows the session title, project or computer with details off.

Open takes you through App lock to the [viewer](#presented-files) for
a presentation, or to the conversation for other alerts. Phones and
computers without this feature open the conversation. A permission or
question opens the session that asked, even when another session started
it. A notice already retired by the account opens the list with an
expiry message. A tap does not answer a request or mark it read. The machine
must still have the request open to accept an answer.

While App lock is open and the conversation is in front and connected,
the phone [reports it open](remote.md#notification-reports). Once
the page has caught up, it marks the finished turn or request it shows
as seen. Seeing a question left at turn end counts as seeing that turn.
Other phones clear the notice when they learn it was seen.
Leaving the conversation, losing the connection, locking the app,
going into the background or three minutes without input ends the report.

In the foreground, Chord can skip a late alert when that report is active
and the page has caught up. Chord must know the event belongs to the machine
and session on screen. For a request, the page must show that request.
For a finished turn, the page must show the turn as finished. An alert
that arrives while the page is still catching up can appear. On iPhone,
when the check fails or takes more than eight seconds, iOS can show the
fixed alert even for the conversation on screen.

Settings is the way to that page. A [hint](sessions.md#hints) also leads
there, once: **Get a notification when it is done**, in a row over the
composer. The row comes with a message you send from the phone, when
everything moves. The words open the page and the × dismisses the hint. It
leaves at the first letter you type, but its row stays, empty, until you
send again, so nothing moves while you write.

Five seconds on screen count as shown, and so do a tap and a dismissal. The
hint is then over on all your devices, and so it is once you have opened the
Notifications page or turned notifications on. It does not come:

- where notifications cannot work: a build without them, no Google Play
  services, an account service that cannot send them, or a session on a
  computer whose Chord is too old for them.
- where Chord or its finished turns are blocked in the phone's settings. A
  phone that has never asked for permission is not blocked, and the app
  tells the two apart.
- on a phone on its side, which has no room for the row.
- until somebody new has begun their fifth conversation, with hints off, or
  before the phone has read the account's hints.

### Messages not sent

With notifications on, an Android phone tells the user when a message they
sent from it reaches no agent, also while Chord is closed:

- The computer refuses it, since the session was deleted or moved or the
  message can't be read, or drops it once it has waited for 3 days there. The
  computer says so in an event, within an hour or not at all. When the event is
  lost, as it can be while the account's keys change, the phone finds out after
  the 3 days, and never of a message the computer had collected.
- No computer collected it in [3 days](#how-long-a-message-waits). Android
  wakes Chord a minute after that, and the phone asks the account how the
  message ended before it says anything. Without internet it says nothing
  until there is some, unless the message never left the phone. Android may
  run this later while the battery saver is on or for an app that is rarely
  used, and setting the phone's clock back delays it too.
- The computer was removed from the account, or the phone can't read an image
  of the message any more.

The notification says “Message not sent to chord on studio”, the session's
title and why, and never the message's words. The lock screen shows “A session
needs you”, as for the others. It stands for 7 days at most from when it was
first shown, however often the phone is locked and unlocked. Opening it leads
through App lock to the conversation, at the message. When the phone can't
read the event at once, the plain “A session needs you” can come first.

The phone keeps a small file of what it told and has yet to tell. The file
holds the ids of messages, times, the reason and the id of the computer a
session moved to, and no words. A notification counts as shown only once Android
took it, so one that was cut off is shown at the next look. One that came due
while notifications were off is shown once they are allowed again. The file goes when
the phone leaves the account, and nothing more is told or planned for that
account.

A message is told of once. Nothing is said of one the user took back, one that
[goes on to another computer](#when-the-session-moved) by itself, one the
computer may have, or one whose conversation is in front. Seeing in the
conversation that it was not sent takes the notification away, and so does
putting its words back or removing it. When Android ends Chord at that very
moment, the notification can stay for its 7 days. A message to a machine or project that
is switched off is told of only in its conversation. Android's channel Messages not sent turns off
these alone.

Where a session moved, the phone decides whether the message goes on as it
does with Chord open. Where it can't go on, the phone tells of it at once: the
new computer is unknown, not in the account or does not collect such messages,
an image is missing, or the words were sent on five times already. While the
account can't say, the phone asks again. Where the message can go on, opening
Chord sends it. Until then the phone says nothing, and tells of it once its 3
days are over.

An answer left in the account does not notify when it was not used.

An iPhone has no such notification. While Chord is closed, the computer's event
can still show the fixed “A session needs you” there, which goes once Chord
reaches the account.

## Host notifications

[Starts and review rounds](#starts-and-review-rounds) use the permission
settings and open the asking session, including when it has a starter.

The machine that runs a session keeps track of each question or permission
waiting for a person and each turn the person started or answered. It does
so with or without a window. An automatic answer or a turn another session
answers for needs no notification. A session started by an agent outside
Chord receives notifications in its own conversation.

With **Use this machine from my others** off for the account, this computer
sends no phone notifications. With it on, every project can notify the
phone unless muted, including projects without a remote. The computer
checks the switch when it creates an event and again before sending it.
A server signed in to be opened sends notifications by default. When it
shares a home directory with the desktop app, it follows the desktop’s
saved sharing choice for that account.

The host creates an event only when the account service offers notifications
and a phone wants the event. Computer input
in the last three minutes holds it back. The host checks keyboard and
pointer idle time locally. Where the system gives none, the desktop uses
input in Chord. On Linux the local daemon can read the last such input
time from the private run directory. Neither the input nor its time goes
to another machine. A machine without a screen is never in use. When
Linux cannot confirm that the screen is unlocked, the desktop reports
nothing as seen. The desktop
keeps its own [background alerts](sessions.md) and shows no second alert
from the phone inbox.

With a current
[open report](remote.md#notification-reports), the host waits up to five
seconds for the person to see the request or turn. For a request, both
the asking session and its starter's desktop dock count. Closing the
last open conversation ends the delay. Nothing is sent for a wait that
ended or was seen in that time. A restart during those five seconds
drops the pending notification.

The host checks the service once an hour after an answer and after a minute
when the check fails. While the first answer or device list is missing, it
keeps waits in memory for up to an hour. A restart drops these candidates.
After a phone writes its choices, it asks connected hosts to read them
again. The daemon also checks every five minutes when it refreshes relay
peers. This covers missed requests and older phones or hosts. A wait
that no phone wanted when the host checked it stays silent.

A message from a phone that the host refuses or drops makes an event for the
account's phones whose choices take the machine and the project. It names the
message by its id, with the session and why it was not sent. Only the phone
that sent the message shows it. Input at the computer does not hold it back.

A question left at turn end always opens the session. For a question with
choices in the main conversation the computer checks the latest
presentation in the session at the time of the request. It must belong
to the current turn and come after the person’s last message or answer.
There is no time limit within that turn. The same rule applies when an
integrated turn finishes successfully. A question still waiting for an
answer keeps its own notice. Permissions, starts and
review rounds always open the conversation.

The sealed event includes the project and agent names. An optional
presentation in the same event names the call by id. The names take
priority when space is short.
It includes the kind and count, and room permitting, the card and the
marked question or closing words. A shortened copy starts with an ellipsis
and keeps the end of the message. The phone shows the full words from
the conversation when available. It gets the files separately.
A question too large to fit comes from the live session when connected.
The phone never offers a partial set of choices.

The host seals the session title, the kind of event, the machine and project
ids and the destination under the account's newest key. A request can include
a line of at most 640 bytes when a phone that wants the event wants the line.
The service receives a random id and a 4,096 byte envelope. A retry sends the
same bytes, including after a restart. The host gives up creating the event
after an hour. A push message has fifteen minutes to arrive and an event
expires after a day.

When the host receives a new key, it seals unsent events again under that
key before sending them. A create already attempted may have reached the
service. The host queues a resolve for the old id. For a wait still unseen
and unanswered, it queues the event under a new id and key in the same
transaction. The original retry and expiry deadlines still apply.
Signing out or changing accounts clears the host's queue.

Seeing a turn or request clears its notice. An answer, withdrawal or turn
end resolves a request. Starting the next turn clears a finished turn
notice. A background turn can begin while a question still waits for you.
The host keeps these changes together with the work left to send.
When a create may still arrive after the wait ends, the host sends a resolve
under the same id so that the late create wakes nobody.

## On an iPhone

The iPhone app runs on iOS 18 and later, on iPhone only, and is built from
source. There is no download. It differs from the Android app as follows.

**Unlocking.** The app asks for Face ID, Touch ID or the iPhone's passcode
through iOS, and does not receive biometric data or the passcode. An iPhone
without a passcode keeps the app closed until one is set. Open settings leads
to the app's own page in Settings, since iOS gives apps no way to open the
page where a passcode is set.

**Locking.** The app locks whenever it leaves the screen, whether the iPhone
locks or another app comes to the front, and asks again on the way back. The
app switcher alone, opened and closed over the app, does not lock it. A prompt
that is cancelled, fails or cannot be shown leaves it locked, and so does an
iPhone that does not say whether it is locked or has a passcode. An open app
locks when the iPhone does not say so on the way back, even from the app
switcher or Control Center. An app that iOS starts while the iPhone is locked
opens its secure storage once the iPhone is unlocked.

**What others can see.** The page is covered in the app switcher, and
the keyboard is put away. On the way back the cover stays until the page has
been drawn again. iOS lets any app be photographed, so screenshots, screen
recordings and mirroring show the app while it is open.

**In the background.** iOS suspends the app soon after it leaves the screen,
so its connections do not last there. It connects again on return. Sealed
messages [still leave](#with-the-app-closed-on-an-iphone).

**Name.** iOS tells apps the model and not the name its owner chose, so the
phone joins the account as "iPhone". The Name row in Settings renames it.

**Adding the phone.** iOS reads the pairing code in the camera's picture, on
the iPhone and without Google's services. It asks for the camera the first
time Scan the code is chosen, or a photo is taken for a message. After a no
it does not ask again, and scanning opens the typed code instead, which says
that the camera was not allowed. It can be allowed later in the app's own page
in Settings.

**Notifications.** [Phone notifications](#phone-notifications) explains what
Apple delivers and when Chord clears alerts.

**The page.** It keeps clear of the notch or Dynamic Island, the home
indicator and the keyboard, upright and on its side. On its side, the message
field takes the room the keyboard leaves and scrolls past that, with attached
images beside it. A swipe from the left edge goes back, as the arrow at the
top does, and first closes an open menu, sheet or dialog. A drag that goes
more up or down than across scrolls, and nothing goes back while text is
selected. Two fingers do not zoom the page. Text follows the iPhone's text
size setting, also while the app runs. The larger sizes for accessibility
show as the largest of the ordinary ones. The page names Face ID, Touch ID, the
passcode and Settings where the Android app names Android's own.

## Making projects from a phone

In **New session**, choose the computer under **On**, then tap **Project**.
On an older computer you can still choose an existing project. Update
Chord there to make or clone one, or to open a folder. A line that needs
the update says so.

**New project** makes an empty folder. Enter a name and tap **In** to
change where it goes. The computer offers the folders that hold its
projects and its home folder. The most recent project’s parent comes
first. The same places apply to making, cloning and opening. They
exclude hidden folders other than home, Chord’s own folders, every
ancestor of home, `/` and drive roots. A mounted home or a mounted
folder holding projects can be a place. The computer leaves out
`/Volumes` on macOS and folders on other disks that directly contain
mount points. A project at `/Volumes/Work` does not make `/Volumes` a
place. A project inside `/Volumes/Work` can make `Work` a place.
The computer checks projects in different places independently. It waits
up to five seconds and lists the places and repositories it could reach.
Making or cloning a project checks only the chosen place. When a
project already has that name there, you can use it.

**Clone a repository** lists repositories on other connected computers
that this one lacks. You can also type a GitHub owner and repository
separated by a slash, or paste a Git address. Tap the repository to
check access. For a server the computer has never met over SSH, verify
its fingerprint before trusting its key. The computer remembers it
for Git and SSH. A changed or wrong key cannot be accepted here.

Choose the name and place and tap **Clone**. You can write the first
message while the clone runs. Starting in a clone asks whether you
trust the folder for the selected agent. Creating an empty folder
counts as trusting it. When agent settings or instructions appear there
before the first start, the phone asks for confirmation.
The computer starts the agent when the clone
finishes, even with the phone disconnected. Each phone can run up to
three clones at once on a computer. Wait for one to finish or cancel
one before starting another. The computer records a new folder or a
finished clone as a project. It appears once in **Project**.

In the sessions list, tap the percentage to cancel. A sleeping computer
shows its last known progress. A stopped clone keeps the message.
A lost connection names the server the computer could no longer reach.
The time beside the message counts from when the computer began the job.
**Try again** starts a fresh clone and asks for trust again when you
start. When the folder is ready but the agent failed to start, **Try
again** starts the same agent there with the saved message.

Cancelling or removing the clone returns its message to **New session**
once the computer confirms it stopped. When another message is there
or a start is in progress, the stopped clone keeps its message. Finish
or clear the draft, then tap **Remove** to take the saved message.
A message typed while cloning stays in the draft until you start.
**Try again** carries that draft to the new clone. When the draft
belongs to another project and the clone has no message, **Try again**
runs in the background. Removing or cancelling that clone leaves the
draft alone. Back leaves a name or address available when you choose
the same action again.

### Opening an existing folder

Tap **Project**, then **Open a folder**. The list opens at the place that
holds your latest project, with Git repositories first. **In** changes the
place. **Find a folder** searches every place at once and puts names that
begin with your words first. Tapping an existing project chooses that
project. Tapping another folder takes it to **New session**, where a line
names the folder and its place and says that it becomes a project when you
start. While the computer reads a folder you tapped, you can tap another,
open **In** or search instead. The first folder is then no longer chosen.

When you start, the phone asks whether you trust the folder for the
selected agent. It says which place the folder is in and names the settings
and instructions it found there. If those change before the session starts,
it shows them and asks again.
**Not now** starts nothing and keeps your message.

If a folder has gone, the phone says so and reads the list again. If it has
gone when you start, your message stays and you choose another project.
While the computer is away or closed to other devices, the names stay
dimmed. When it does not answer or denies access to a place, the phone says
what to do there, and the other places still work. After a lock or a
restart the list comes back at the same place, search and position. The
question of trust also stays through a lock. After a restart, start the
session again to see it.

A start that stops after the computer accepted it stays in the sessions
list with its message. **Try again** looks at the folder afresh and then
takes the message back to **New session**. If the computer does not answer,
the start and its message stay in the list. A folder that has gone offers
only **Remove**.

The computer offers the folders directly in each place. A folder that
holds projects leads to its own list. It cannot itself be opened this
way.

The list leaves out files, hidden folders, links, junctions, macOS
packages and Chord’s own folders, including Chats. In the home folder
it also leaves out system folders such as Desktop, Documents and
Downloads unless they hold projects. On Linux the computer uses the
configured XDG user directories and defaults for missing entries.
Listing home counts reported projects in system folders without
looking inside. When you enter one, macOS can ask for permission on
the computer. A system folder that no longer holds a reported project
gives an empty list. Denied access gives `noAccess` and a missing
folder gives `gone`. Other places stay available.

Picking a folder changes nothing. Starting there opens it as a project.
The phone asks whether you trust the folder for the selected agent,
even with no settings or instructions present. An agent that already trusts the
folder needs no confirmation. An agent without a trust record always
needs confirmation. In a linked worktree the phone can grant trust
only to the chosen folder. [Agent trust](../integrated.md#trust)
explains how far each agent applies a grant.

### Project calls

The hello capability is `phoneMakeProjects`. The phone list exposes it
as `machine.phoneMakeProjects` and includes `machine.projectJobs` (an
array of Job records for this phone, both fields optional on old lists).
Opening an existing folder also needs `phoneOpenFolders` in the
greeting and `machine.phoneOpenFolders` in the list. An absent flag
means the computer needs an update for that operation.
Use `conversationCall(machine, "", "phone_project", params)`. Send only
the fields shown. Paths are opaque strings returned by this computer.

* `{op:"choices"}` returns `{places, repositories, jobs}`. Each place is
  `{path, label, count, home}` with a display label such as `~/dev`, a
  project count and a boolean. The most recent project's parent comes
  first. Each repository is `{name, remote, address}` with a normalized
  remote and a usable address. Combine the other computers' lists in
  project order, excluding remotes already here. Jobs are Job records.
  An optional `cut: true` means some projects did not answer in time.
* `{op:"folders", path}` takes an exact place path and returns
  `{folders, cut}`. Each entry is `{name, kind, count?}`. Git repositories
  (`git`) come first by the modification time of the `.git` directory,
  newest first. For a linked worktree with a `.git` file, the computer
  uses the folder’s own time. It does not run Git. Ordinary
  folders (`folder`) and places (`place`, with a project count) follow
  in alphabetical order, then existing projects (`project`). Only the
  first 2,000 entries are sent. A true `cut` means there are more.
* `{op:"folder", path, name}` takes one exact folder name and returns
  `{state:"folder", value, name, agents, signedOut, stamp, has, trusted, scope}`.
  The project and agent fields match `phone_projects`. Keep the opaque
  string `stamp` for opening. For each agent value, `has` lists known
  top-level names such as `.claude`, `.mcp.json` and `CLAUDE.md`.
  The `trusted` array lists agent values needing no question. The
  `scope` object gives each agent’s trust wording where available.
* `{op:"open", id, path, name, agent, text, trust, stamp, seen}` returns
  one Job for opening and starting. Save a fresh UUID and repeat the
  whole request unchanged after a lost reply. Send the selected agent’s
  array from `has` as `seen`. Send `trust:true` only after confirmation.
  A changed list or missing consent gives `trustRequired` with that
  agent’s current array in `has`. Show it before asking again. The
  computer checks the folder’s identity before recording trust and
  again before starting. A replacement needs a fresh pick.
* `{op:"target", path, name}` returns `{state:"free"}` or
  `{state:"project", project}` with the path matching an existing project’s
  `value` in `phone_projects`.
* `{op:"check", path, address}` takes owner/repo or a Git address.
  It returns `{state:"readable", url}` or
  `{state:"unknownKey", url, host, port, fingerprint, published}`.
  A false published value means a wrong key. Only null or true allows
  `{op:"trustKey", path, url, host, port, fingerprint}`, which returns
  `{state:"trusted"}`. Check again after accepting.
* `{op:"make", id, path, name}` or `{op:"clone", id, path, name, url}`
  returns a Job. Use the readable URL. Save a fresh UUID as id before
  sending. Repeat unchanged after losing a reply.
* `{op:"start", id, agent, text, trust}` uses a make or clone Job id and
  an agent value from the Job. Send true for trust only after confirmation.
  A clone always needs confirmation. A folder made by the phone also
  needs it when it has its own agent settings or instructions. On
  `trustRequired`, ask and repeat with true after approval. Ordinary
  files do not prevent starting or retrying in the same folder.
  Returns the Job, including
  while waiting for the clone. Repeat unchanged to recover the result.
* `{op:"cancel", id}` stops a clone and returns the Job.
  `{op:"remove", id}` dismisses a failed or cancelled Job and returns
  `{state:"removed"}`. Save its message locally first. Try again with a
  fresh id and confirm trust for the new clone.

A Job has `{id, at, path, name, project, url, state, percent, agent, text,
token, kind, agents, signedOut, has?}`. The start time `at` is in Unix milliseconds.
Path is the parent, project the full folder, url null for an empty or
existing folder. Percent is 0 to 100. Agent, text, session token and
failure kind are nullable strings. Agents and signedOut match a
`phone_projects` entry. State is `cloning`, `ready`, `starting`,
`started`, `failed` or `cancelled`. A started job gives the session token.
The list can omit started jobs once the session appears. An interrupted
clone fails with its message kept. A saved `open` job can fail with
`kind` set to `gone`, `trustRequired` or `refused` when the folder,
settings or phone access changes during the start. A `trustRequired`
job includes the selected agent’s current names in `has`. Inspect the
folder again before a new attempt.

When a drive stops answering after the computer saves an `open` job,
the job can stay `starting` until the drive answers or Chord restarts.
It cannot be removed while starting. Repeat the same request with
the same id to check the job without starting another session.

A refusal returns `{state:"error", kind, message?, has?}`. Kinds are
`invalidName`, `taken`, `invalidPlace`, `invalidAddress`, `refused`
(with Git's diagnostic in message), `changedKey`, `wrongKey`,
`unreachable`, `noGit`, `trustRequired`, `agentUnavailable`, `unknownJob`,
`tooMany`, `conflict`, `interrupted`, `cloneFailed`, `startFailed`, `failed`,
`gone`, `noAccess` and `noAnswer`. A missing or replaced folder gives
`gone`. A read denied by the computer gives `noAccess`. After five
seconds a pending listing or folder inspection gives `noAnswer`.
This includes the inspection before `open` saves a job and the checks
for `target`, `make` and `clone`. Those checks and the check before
`start` include time spent waiting for a read slot. The Git transfer
and the clone worker's check of the installed folder can take longer.
The `choices` reply includes the places and repositories that answered
within one five-second wait and the phone’s jobs. Requests for the
same list or the same folder share one pending read. Both project
lists share a limit of one pending read per project. These reads
leave the two slots for operations on the parent place free.
Reads on the same identifiable disk outside the home disk share four slots.
The computer allows 64 pending reads in total. Across connections it
accepts four simultaneous `folders`, `folder`, `open`, `target`, `make`
and `clone` requests per place and four `choices` requests. The total
limit is 128 requests. A saved `open` releases its request slot
before launch. Requests over a limit give `noAnswer`.
A rejected call can mean the connection was lost.

Each phone can run three clones at once and keep 4,096 jobs for 30 days.
Removed jobs do not count. A limit returns `tooMany`. A name too long
for the file system returns `invalidName`. Accepting the same key again
returns `trusted`. A connection failure during key acceptance or cloning
gives `unreachable`. Other clone failures give `cloneFailed`. Quitting
during a clone gives `interrupted`.

Making a folder, finishing a clone or opening a folder adds the project
on the computer without selecting it or changing the default clone
location. A server keeps the project for the next window. After a
failed or interrupted start in a made or cloned folder, repeat `start`
on the same job with the same or edited message while the original
folder remains. For a failed `open`, keep the message, remove the
failed job and use a fresh `folder` and `open` with a new id. An existing
folder joins the project list once the agent starts. Ordinary
`phone_start` calls can then use it and check agent trust.

A ready job with no requested start retires when any session starts in
its project on the computer or from a phone, or when the job is over
24 hours old. It disappears from the list and `start` returns
`unknownJob`. The project stays open for ordinary `phone_start` calls.

Waiting and failed jobs keep the message. Once started, text is null
and a hash identifies retries. Removing the phone or closing the computer
to other devices stops its clones, fails waiting jobs and clears their
messages. An unreadable job is skipped. When the job list cannot be read,
the session list omits `projectJobs`.
