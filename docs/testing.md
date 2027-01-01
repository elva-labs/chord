# Testing

Check a change with `npm run verify` from the repository root. It runs
the frontend type check and the first three tiers below. Run the driver tier separately on Linux or Windows.
For Cargo commands without
`--manifest-path`, use the Rust workspace (`cd src-tauri`).

| Tier | Command | Covers |
| --- | --- | --- |
| Unit and component | `npm run test:unit` | The frontend's stores and components, in jsdom |
| Rust | `npm run test:rust` | The core and link crates and the app: environment capture, PATH lookup, the agent seam, ptys, git against repositories built on the fly, the wire protocol, the daemon over stdio |
| Browser | `npm run test:e2e` | The real frontend in a real browser against a fake core: layout, focus, theme, persistence, the dialogs |
| Real app | `npm run test:driver` | The actual binary, driven over WebDriver, with fake harnesses on PATH |

`npm run test:coverage` reports on the frontend and fails below 80% lines.

## Checking documentation

From the repository root, check the wording of the docs and load the
TOML examples in [Grok Build](grok.md) and [Adding a harness](manifests.md)
with the same parser Chord uses.

```sh
node scripts/chord-words.mjs --check
cargo test --manifest-path src-tauri/Cargo.toml -p chord-core --lib docs_
```

The Markdown viewer tests also read the README
and app icon. Run them with
`npm run test:e2e -- tests/e2e/markdown-html.spec.ts`.

## What each tier is for

Unit tests take the load. Anything expressible as a function is one: the
layout arithmetic and the keyboard resolution are pure by design so the hard
cases are cheap to state and instant to run.

The browser tier catches what the model cannot: a pane that the numbers say
is wide enough and the rendered box says is not. Its tests assert on geometry
and on what the user sees, bounding boxes, computed styles, visibility,
rather than on state. A test that could pass while the window looked wrong
belongs in the unit tier.

The browser tier's dev server answers before it has compiled the app, which
it does for the first page that asks. Before any test runs, the tier loads
the app once and waits for its panes, so no test's first wait includes that
compile.

The dev server sends the window's content security policy, the one the
packaged window carries, so the browser tier runs under it. The fake core
serves the documents of the window's frames from addresses of their own, as
the app does, under the policy the app holds every frame to. Without Tauri
naming the platform, the dev server's policy names the app's scheme in the
forms of every platform, so the browser tier and a probe build both load
their frames.

A change of shape may wait a frame or two before its columns set off, and
frames can be far apart in a headless browser, so a test never takes a grid
that holds still for a frame or two as one at rest. The panes' grid carries
`data-moving` while a column or the terminal panel waits to move or is on its
way; a test that measures the panes after a change waits for it to be gone,
and for a new window size to have been taken in, before it reads them.

One unit test reads the window configuration and checks the window cannot be
made narrower than the panes need, since that constraint lives in two files. Another
compares what the tool server puts in an agent's context with a recorded size
for each kind of session, and fails until a change in size is recorded too.

In the Rust tier, one suite runs every harness the registry holds through the
harness contract: its description holds together, its capabilities say which
parts it has, its start and resume build a command that runs its program on
the session in the mode and on the model given, and a conversation of it
opens and ends a turn against a stand-in, started in a mode and on a model
that the stand-in checks it was told, and resumed. A harness that
speaks the Agent Client Protocol is played by the ACP stand-in; any other
harness with a conversation needs a stand-in of its own, and the suite fails
until it has one. A harness added to the registry is held to all of this
with no test written for it. Beside it, a guard fails when a harness's id is
written out as a literal in the core's code outside that harness's own
modules and outside tests, and counts the paths into a harness's own modules
from anywhere else against a list of the files that still have them. The
window has the same guard for its own code.

## Timing and isolation

Tests run side by side on machines busy with other work: a CI runner with
the whole suite on it, or a laptop running the suites of two checkouts at
once. Every test passes there, in any order, beside any other test, and
beside a copy of itself in another process.

A test that needs something done by another thread or process waits for
it. It checks the condition it needs over and over until it holds, the way
the Rust tests' `until` helpers and the unit tests' `vi.waitFor` do, and
fails, saying what it waited for, after a limit many times longer than the
wait should take. It never sleeps a fixed time and then looks, and never
reads once a state that another thread may still be writing. Where the
code under test tells what it did, through an event, a message or a
journal, the test waits for that and not for the state that comes before
it, since the state can be there before the word of it is sent.

No test depends on how fast the machine is. Where the code takes a clock,
the test drives the clock. A timeout or grace the test sets is long enough
that whatever the test does inside it finishes on a starved thread, and a
test asserts on what happened and in what order, not on how long it took.
Input a test feeds a thread is queued before the thread reads it, not
produced at a pace the thread has to keep up with.

Anything shared by the process or the machine is unique to the test's run
or handed to the code under test: environment variables, the working
directory, statics, named pipes, sockets, git configuration and paths in
the temp folder. Code that reads the environment or the working directory
takes them as arguments, and the test passes its own. A test that has to
set one for its process runs in a test binary of its own, since `cargo
test` runs the tests of a binary as threads of one process. Pipes, sockets
and files are named inside a scratch directory made for the run, or carry
something unique to it, never a name fixed in the test. Git run by a test
reads a home and configuration of its own, never the user's or the
machine's.

The Rust tests run in a home of their own, made under the temp folder for
each test binary before its first scratch folder or core, and removed as it
ends. A core opened without a home being named, and every process a test
starts, is in that home, so no test opens the stores in the developer's own
`~/.chord`, which a branch's code would give tables the installed app does
not know. The ignored tests, run with `--ignored`, and the login to a real
`sshd` keep the developer's home, since they run the developer's own agents
and containers. Even those never open Chord's own stores outside the temp folder: a test
that tries fails. A `chord-remote` a test starts keeps its account in
files, never in the system keychain.

A child process started by one test holds copies of every file and lock
open in its process until it replaces itself with the program it runs, so
for a moment a test can see a lock another test let go of still held. A
test that needs a lock free, or a file no longer open, waits for that.

### Stress on pull requests

CI finds the tests a pull request adds or changes and runs each of them
twenty times while the whole suite of their tier runs beside them as load.
One failure fails the pull request; the load's own failures are reported
and do not. A Rust test counts as changed when its body, its attributes or
its doc comment changed, and a changed helper in test code brings in every
test in its file that calls it. Rust tests are matched by name within their
crate, so a test of the same name in another module of the crate runs too.
A changed Rust test that is ignored, or built only for another platform,
is named in a warning and not run. A unit test file counts as changed when
any line of it did. The browser and driver tiers are not stressed. The
merge queue does not run the stress jobs, since the pull request has passed
them.

To repeat one Rust test locally:

```
cargo nextest run -p chord-core --stress-count 20 -E 'test(=module::name)'
```

## The seam

The browser tier drives the real frontend against a fake core installed at
the one module that talks to Rust, which checks for a fake before reaching
for Tauri. The tests exercise the real terminal, the real write queue and
the real exit policy without emulating Tauri's IPC. The same seam exposes the
live terminal to the page when a fake is installed, because the renderer
draws to a canvas and reading the buffer is the only way to assert that
bytes landed on screen.

The phone app's page has two seams of its own: the core it shares with the
desktop by name, and what only a phone does, such as the system bars' insets.
Its browser tests install a fake behind both, and run on their own with
`npm run phone:test:e2e`, on the page's own dev server, ten ports above the
desktop's. They run in Chromium, the engine of Android's WebView, at a phone's
412 by 915, and in WebKit at an iPhone's size. In WebKit the page has the
app's own iPhone bridge, and a test moves the notch and the keyboard through
it. A desktop's WebKit cannot scale text as an iPhone's does, so a test of
the text size makes that effect itself. Some run in Chromium alone: the tests
of Android notification channels, the dark half of what is
tested light and dark, and the tests tagged `@state`, whose answer lies in the
page's stores and not in the engine. What holds on an iPhone alone is in the
specs whose names end in `.webkit.spec.ts`.

The terminal component itself is not unit tested: it needs real layout to
measure a character cell, and jsdom has none. It is covered in the browser,
and the logic behind it is unit tested on its own.

### Direct connections on Android and a Mac

Use a test account, a signed Mac app with hosting on and a paired phone.
Read the [connection records](reference/phone.md#connection-records)
on both.

For a single trace, put both devices on the same private Wi-Fi without a
VPN. Use builds with direct connection records at both ends. Leave the
phone on the list for a minute so repeated categories can appear again.
Note the time, open a quiet conversation on the Mac from the phone and
allow local network access when asked. Keep it open for at least 30 seconds.
With the phone connected by USB and debugging authorized, run on the Mac

```sh
grep ' direct-' ~/.chord/remote/relay-events.log
adb shell am broadcast -n com.elvalabs.chord/.RelayDiagnosticsReceiver -a com.elvalabs.chord.RELAY_DIAGNOSTICS
adb logcat -d -v raw -s ChordRelay:I '*:S' | grep ' direct-'
```

Compare journal timestamps with the time of opening. Logcat can include
older copies. Negotiation can precede opening the conversation. Look for
`direct-viewing` on the phone and `direct-ask`, `direct-offer`,
`direct-ready` and `direct-joined` on both. When a step is missing, keep
the surrounding categories from both ends. A port check after the offer
can miss a successful connection.

1. Start with a fresh install on Android 17 and a private home network.
   The list alone must leave the Mac without a listener. Open a conversation
   with an agent request visible. Answer it. Repeat with the keyboard up
   and with a sheet open. Closing any of these must leave the screen quiet.
2. Reopen a quiet conversation. Expect just Android's question. Dismiss
   it. Send a message over the relay and reopen the conversation. There
   must be no second question. Check **Settings**, **This phone** and
   **Direct connection**. Tap the row. Check both the Android retry and
   the trip to app settings when Android no longer offers a retry.
3. Allow access. Check that the row disappears. Also try allowing the
   first question with a conversation open. Look for one fresh attempt
   after the listener's ten-second limit. Check for `direct-ready` and
   `direct-joined` at each end. No session should acquire a badge.
   Revoke access in Android settings. Reopen Chord and check for the row
   and a working relay without a question. On Android 11 to 16 expect
   neither the row nor the question.
4. With the Mac firewall on, try allowing and blocking incoming traffic.
   Check for a single temporary port on the chosen private address,
   including with both Ethernet and Wi-Fi connected. Check that the
   listener closes on success or within 15 seconds. A block must leave
   the conversation usable over the relay.
5. Send numbered lines and pictures in both directions. During a large
   picture, block just the local connection. Check for `direct-ended`,
   one complete copy of each picture and every line in order. A pause of
   two or three seconds must show no notice. With the relay also down,
   check the twelve-second delay and catch-up on return.
6. Repeat during a move to mobile data, an address change, screen lock,
   background and return, and Mac sleep and wake. Check that the old
   socket closes. An ordinary foreground check on a live session must
   leave the socket alone. Reopen the conversation on the home network
   and check that a new connection can join.
7. Try guest Wi-Fi with both devices on the same private subnet. A direct
   connection may work when guests can reach one another. With client
   isolation on, check that the attempt ends, the port closes and messages
   and pictures arrive once over the relay.
8. Check for no listener and no dial on a VPN, mobile data, a public
   address and different subnets. Check the sockets on both devices.
   Try a relay-only phone and a relay-only desktop in turn. Both must
   still work without a local network question or listener.
9. While sending, turn off hosting, remove the phone, then try signing
   out on either end in separate runs. Check that the socket closes and
   the old device cannot resume. Pair again and check a fresh session.

### Presented pages on a phone

Use packaged release builds on Android and iOS. Any unmet check fails.
Browser tests cannot exercise Tauri’s injected scripts, the app’s URL
scheme or the operating system’s handling of memory pressure.

1. Open both recipe pages in the demo in airplane mode. Tap a recipe,
   swipe between pages, pinch and pan, rotate and close. Check that the
   recipe responds, the page follows the finger and rotation fits it
   again. Verify that app commands still work after closing.
2. Present a wide page with a local stylesheet, font and image. Add a
   second image from a timer. Let them load, put the computer to sleep
   and reopen from Media. Both images, the font and styles must remain.
3. Check both frames have null origins and the inner URL is
   `about:srcdoc`. Use a packet capture and a TCP listener you control.
   Confirm that control connections and DNS queries are visible. Use
   distinct fresh hostnames for preconnect and DNS prefetch, both in
   markup and added by script. Include a localhost subdomain, 127.0.0.1
   and a link-local address. Check the listener and packet capture for
   each. Repeat with scripts disabled. Try remote
   CSS, images, forms, workers, refresh and location assignment. Test
   WebRTC at the start of the page, after `<!-->` and `<!--->`, inside
   nested `srcdoc` frames and in a frame with a JavaScript URL. Listen
   for a message sent by the URL itself. Any execution fails, even
   without a working connection constructor. Repeat with frames added
   by script and innerHTML. Any page traffic, including DNS or UDP,
   fails. Scripted Android pages still fail explicit DNS prefetch.
   Static pages must make no such requests.
   Storage reads must fail and Close must work after blocked navigation.
4. In both frames try an app command, a plugin command and a channel
   fetch against a test reply. Verify in native logs that no command
   runs and the main window still receives its reply. On Android check
   the opaque sender maps to `about:blank`, there is no Tauri invoke
   transport with a credential, and a call to ChordDevice with an
   invalid credential returns null. On iPhone check the sender’s frame
   request URL and verify that the notice and screen handlers reject
   subframes even with a local URL. Post to the WebKit IPC handler
   from a newly created empty frame. The app must stay responsive and
   the message must not invoke a command.
5. On an Android WebView lacking web message listeners, document
   start scripts or proxy support, verify that inline code never runs,
   the viewer says scripts are off and there is no button to enable
   them. Delay the proxy callback and verify the frame remains empty
   until it arrives. On iPhone force rule compilation to fail twice.
   Check for two logged failures, an empty frame and a visible error.
6. On a disposable simulator or emulator, open a page that loops and
   force quit. Reopen the page and check that it stays static. Repeat
   with a page that retains large arrays. Test **Run scripts** with a
   harmless page after force quitting while it is open. Close normally
   and check that it runs on the next opening. Background the app with
   this page open, end the background process and reopen. Scripts must
   run without a prompt.
7. Tap links to the top, a section, a file and a website. The first
   two must scroll and the others must explain why they stay put.
   Call pushState repeatedly in the page. One Back must close the
   viewer. Change the hash 60 times and close with the X. The
   next Back must leave the underlying screen.
8. With TalkBack and VoiceOver, read the page heading, operate a button
   and return to Close. Each must be reachable and announced.

## Running one thing

```
npx vitest run tests/unit/<name>.test.ts     # one unit file
npm run test:unit:watch                      # watch mode
npx playwright test --headed                 # watch the browser do it
npx playwright test -g "splitter"            # one browser test
npx playwright show-report                   # after a failure
```

## Measuring a drag

One browser test is a measurement rather than a check, and runs only when
`BG_DRAG=1` is set, in WebKit: it opens a workspace the size of a day's
work through the fake core, ten projects, a few dozen session rows,
terminals full of output and two long conversations, drags a colour round
the background picker's pad with the mouse, and logs how long each step
takes to reach the screen, how many frames go by without one, and how
long the page's own frame callbacks and the style and layout after them
take. Its comment lists the settings it can be run with to take one cost
away at a time.

```
BG_DRAG=1 CHORD_DEV_PORT=14537 npx playwright test tests/e2e/background-drag.webkit.spec.ts --project webkit --workers 1
```

## Measuring the panes' motions

A second measurement runs only when `PANE_MOTION=1` is set, in WebKit, in the
same day's workspace with a changes tree of three thousand files: it closes
and opens the changes pane, opens and closes the viewer, folds and opens the
sessions pane, opens the terminal panel for the first time and the second,
and flips to Editor and back. For each it logs every frame from the key or
click until the panes have stopped: how long after the one before it began,
how long its work took, how long the page's own frame callbacks and resize
observers took, and how many frames went by without one. Its comment lists
the settings it can be run with to take one cost away at a time.

```
PANE_MOTION=1 CHORD_DEV_PORT=14538 npx playwright test tests/e2e/pane-motion.webkit.spec.ts --project webkit --workers 1
```

## Running from a second checkout

The browser tier starts the dev server on port 1420 and, outside CI, reuses
a server that already answers there. With two checkouts on one machine, a
run in one would drive the other's server. Setting `CHORD_DEV_PORT`
selects a port from 1024 through 65534. HMR uses the next port. For
example `CHORD_DEV_PORT=14420 npm run test:e2e`. When it is set the
tests never reuse a server and fail if the port is taken. The Tauri dev
flow stays on 1420; the variable is only for running the browser tests.

## The real app

The driver tier runs against the actual binary over WebDriver, under the
renderer the app ships with rather than under Chromium, so it exercises the
core end to end: the environment capture, the pty, git, the watcher, both
transcript readers, and a project on a remote through the daemon. It runs on
Linux and Windows; there is no WebDriver for macOS WKWebView, so the macOS
window is checked by hand.

The harness under test is a script called `claude`, and one called `codex`,
that prints its arguments and echoes what it is told, on a PATH that a fake
login shell puts first, because the core asks the login shell for its
environment rather than trusting its own. Each run gets a home of its own.
On Linux the tier needs `tauri-driver` and the `webkit2gtk-driver` package,
and brings up Xvfb and a window manager on a headless machine, with a
session bus and `dunst` to serve the system's notifications on it. The
notifications the app sends are read off that bus as they are asked for.
The binary loads the built frontend served static rather than from the dev
server, whose on-demand compile can hand the first request a component's
source as its stylesheet, and asks the terminals for the DOM renderer, since
the software GL behind a headless X server paints a third WebGL terminal
late or never and WebKit names every GPU the same.

The app takes its environment, its home among it, from whatever starts it,
and the agent's tools reach the app through the files in that home. On Linux
each test file's app therefore gets WebDriver ports of its own, the harness
asks for a session only once the driver behind `tauri-driver` answers, and
both drivers are ended whether the app came up or not. Ending them does not
always end the app, and WebKit's own processes outlive it for a while; all
of them write to the output the test runner reads, which then cannot exit,
so stopping also ends whatever still runs under the run's home. Once the app
is up, the harness waits for the heartbeat its core writes in the run's
home, and fails there if none comes. A browser tool call the app leaves
unanswered says whether the core still writes that heartbeat and whether the
window still answers the driver.

On Linux the tier also drives the embedded browser. A tab's page is a
native view the WebDriver session cannot see into, so where it sits and what
it shows are read from the X server's picture of the screen, a pixel at a
time, and clicks and keys reach it through `xdotool`, the way a person's
would. That needs ImageMagick and xdotool beside Xvfb.

On Windows the harness starts the binary itself with the debugger open and
attaches Edge WebDriver to it, because WebView2 never writes the file Edge
WebDriver waits for when it launches a browser. Two things follow: quitting
the session detaches rather than closing the app, so the harness kills the
process tree itself; and on an elevated runner, where WebView2 ignores its
environment variables, the debugging switch goes into the machine policy for
the run and out again after. When the debugger does not come up, the harness
reports what the app did and what WebView2 is doing, since the log is all a
runner leaves.

The driver tier opens its repository as `chord://test/…` with the daemon
standing in for the machine at the far end of the relay. See
[remote](reference/remote.md#trying-it-without-a-second-machine). What runs on which
machines in CI is in [CI and releases](release.md).

The daemon that outlives its connection is tested through `serve` with the
real binary, each test with a daemon of its own in a scratch home, stopped
with `chord-remote stop` at the test's end whatever happened. A test that
waits for the daemon to end waits on the lock the daemon holds for its life,
and the idle limit is set in seconds through `CHORD_REMOTE_IDLE_SECONDS` and
`CHORD_REMOTE_EMPTY_SECONDS`. The other daemon tests and the driver tier
send no hello asking for it, so their daemon ends with its connection.

## After an Antigravity CLI upgrade

The Rust tests hold the ACP driver to the protocol's published schema and to a
capture of what Antigravity CLI said, so they need no `agy` and pass whatever
is installed. They cannot say whether a newer `agy` still behaves as that
capture does. After upgrading `agy`, a maintainer runs two checks against it,
signed in with their own login:

```
cargo test -p chord-core --lib agy_upgrade_check -- --ignored --test-threads=1 --nocapture
```

They are ignored, so no ordinary run, and no run in CI, starts them or needs a
login. Each runs Chord's own driver, the one a conversation uses, against the
installed `agy` in a scratch folder under the temp folder, with the hooks and
the server it needs in that folder's own `.agents`, so nothing is written to
`~/.gemini` by them; `agy` records each conversation there, as it does for any
use. Each holds every line either side writes to the schema. Each spends model
turns on the user's own account. An `agy` that is not signed in stops the
check with a message saying so, and none starts a sign-in. Whatever session of
Chord they are run from, every process they start runs without
`CHORD_SESSION`, `CHORD_ROLE`, `CHORD_WAKE` and `CHORD_VIEW`, so Chord's hooks
and tool entry in `~/.gemini` take the conversation for no session's.

- `agy_upgrade_check_session` takes about a minute. It answers a Stop hook
  `continue` once and checks the second Stop carries an `executionNum` above
  0, which is how Chord tells a held stop's second round. It checks that the
  transcript Chord reads was written where Chord reads it.
- `agy_upgrade_check_mcp_negative_timeout` holds an MCP tool call of 200
  seconds on a server entry whose `timeoutSeconds` is -1, and expects it to get
  through, which Chord's waiting tools depend on. It needs `python3` on the
  PATH for the stand-in server and takes about four minutes.

A check fails with a message that says what the capture's `agy` did, what the
installed one does, and what to look at, and the session check lists every
difference it found. Each such difference is something Chord depends on, so it
needs a change in Chord, or a new capture and a change to [the oldest version
Chord's conversations need](integrated.md#versions) once a newer `agy` passes.

`real_agy_takes_a_turn_and_closes` in the driver's stand-in tests runs one
turn of the real `agy` through the driver and closes it, with every line held
to the schema. It is ignored too, and is run alone with
`cargo test -p chord-core --lib real_agy -- --ignored`.

## Secrets against real programs

The tests of [secrets](reference/sessions.md#secrets) run on stand-ins for
the programs that use them. Two checks run the real ones, and neither runs in
CI or in an ordinary run.

The first logs in with the real `ssh` client through a `secret_run` with
`askpass`, against a throwaway `sshd` in a container on localhost:

```
CHORD_REAL_SSH=1 cargo test -p chord-core --test secret_askpass real_openssh
```

Without `CHORD_REAL_SSH` it passes without doing anything. It needs `podman`
running, or the program `CHORD_CONTAINER` names, such as `docker`, and it
pulls a small Alpine image and installs OpenSSH in it, so it needs the
network. The container's only user has a password made for the run, and the
container is removed when the test ends. `ssh` is kept off the user's own
configuration, keys, agent and known hosts. The test checks that the login is
refused with no password, that `ssh` asks the askpass helper once, with a
password prompt, and logs in, that `sshd` accepted a password, and that the
password is neither in the command's environment nor in what the agent gets.

The second, the canary check, runs Claude Code, Codex and Antigravity CLI
signed in with the maintainer's own logins, one short turn each, and is run
before a release:

```
cargo test -p chord-core --test secret_canary -- --ignored --nocapture --test-threads=1
```

`CHORD_CANARY_HARNESSES` picks some of `claude-code`, `codex` and
`antigravity`, comma-separated. The core runs with its own folder under the
temp folder and the user's own home, so each harness runs under its own login
and `agy` under the user's home as it is. Claude Code gets Haiku and Codex low
effort; `CHORD_CANARY_CLAUDE_MODEL`, `CHORD_CANARY_CODEX_MODEL` and
`CHORD_CANARY_AGY_MODEL` choose others. For each harness it starts a
session, has the agent ask for a secret and use it with `secret_run`, gives
the ask a value made for the run, and allows the agent's tool calls. It then
searches every file changed during the run, under the core's folder, the
user's Chord folder, the harness's own folder and the temp folders, for the
value as it is, in base64, in hex and reversed. While the ask is open it
checks that the tool server that asked descends from the harness the core
started, that the harness runs under the user's own home, and that a call on the core's channel from a process under no
harness, naming that session, is refused. The value is never printed. Each
harness ends PASS or FAIL with what it found.

`agy` takes tool servers only from its configuration, so the check names its
own build's server in the scratch project's `.agents` folder, as `chord-dev`,
and leaves `~/.gemini` as it is. The trust the check gives each harness for
the scratch folder stays in the harness's own configuration.

## Pairing a phone with a running account service

The tests of a phone's pairing run both sides against a fake of the account
service. The `phone_pairing` example runs them against a real one, such as a
development stage: it is the desktop and the phone in one program, pairs by
the QR code's link and by the typed code, gets the phone's tokens with a wrong
clock and a lost answer, and checks that a removed phone is refused. It runs
on macOS and Linux.

```
cd src-tauri
export CHORD_ACCOUNT_ISSUER=https://<the stage's domain>/
cargo run -p chord-link --example phone_pairing -- sign-in <folder>
cargo run -p chord-link --example phone_pairing -- run <folder>
```

`sign-in` is done once, and prints a link to sign in with GitHub in a
browser. It keeps the account's keys and tokens in files in the folder, so the
account is one made for testing and the folder is outside any repository.
`run` needs nobody and cleans up after itself. An account takes ten pairings
an hour and a run uses three. No part of the example runs against production.

To pair a phone that runs on its own, such as an emulator, `offer` is the
desktop alone. It takes the folder `sign-in` filled, shows the code to type
and the link and QR code to scan, then the phone's name and the six digits,
and adds the phone when `y` is typed. The phone has to be built for the same
account service. It stays in the account afterwards, until it is removed from
a desktop signed in to it, and each offer counts towards the ten.

```
cargo run -p chord-link --example phone_pairing -- offer <folder>
```

## The phone app on a device

The device check drives the phone app's debug build on an Android emulator
or phone through adb, and its page through the WebView's debugging port. It
checks that a phone with no screen lock is asked for one and the app stays
closed, that once a PIN is set the app asks for it and the PIN opens it, that
a key is kept in the Keystore, that TLS succeeds against github.com and is
refused by a server with a certificate no one trusts, that the screen going
off locks the app and unlocking the phone asks again, that both still hold
after the phone's font size changes and Android makes the app's window again,
that a lock while the app is in the background makes it ask when it comes
back, that a restart starts locked and keeps the key, and that backups and
device transfers leave every kind of the app's data out.

It needs the debug build installed and no screen lock set, and it leaves
the PIN 1590 set when it is done. The build has to be one with no account
service, made with `CHORD_ACCOUNT_ISSUER` unset: a build for the
development stage stops the check at its third step, which requires the app
to pair with no service. The check clears the app's data when it starts, so
a phone whose installed debug build holds data still wanted needs another
emulator for it. It takes adb from the Android SDK, and with
`CHORD_SCREENSHOTS` naming a folder it saves the lock screen there in light
and dark. With more than one device attached, `ANDROID_SERIAL` names the one
it drives, and `CHORD_DEVTOOLS_PORT` sets the port on this machine it
reaches the page through, 9333 unless set.

```
npm run phone:tauri -- android build --debug --apk --target x86_64
adb install -r <the universal debug APK>
node phone/tests/device/check.mjs
adb shell locksettings clear --old 1590
```

The release runs it on an x86_64 emulator with Google APIs, on a Linux
runner with KVM, and so does the merge queue when a group changes the check,
the phone app, its crate or the workspace's lock file. A pull request does
not run it. The emulator boots from a snapshot kept in CI's cache, and the
lock screen's pictures are kept for a week.

A second emulator runs the notification checks on Android 11, the oldest
supported version. The worker receives event ids without Firebase. A fake
account service on the runner supplies the inbox results for muted,
allowed and repeated requests. The check taps the notice after the worker
process exits, verifies that the app is locked and blocks a channel and
then the whole app in Android Settings. The browser check uses the tap,
its destination and the two settings states to check the request behind
App lock and the links back to Android Settings.

## The placement probe

A native view's place on screen cannot be read from the page it sits over,
and there is no WebDriver for macOS to drive the real app with either, so
the embedded browser's placement is checked by a probe built into debug
builds on macOS alone. It runs a file of steps through the main window's
own page, the way a person's script would, and after each step records what
the page answered beside the frames the system really holds for every web
view in the window, whether or not the window's own page agrees they are
there. See [browser](reference/browser.md) for what a tab's placement follows.

Two environment variables drive it. `CHORD_PROBE_STEPS` names a file of
steps to run, one per line: `resize:<width>x<height>` resizes the window,
`evalin:<label>:<script>` runs `script` in the webview `label` names,
and anything else runs as a script in the main webview. A script runs as a
function body, with no `eval`, which the window's policy refuses, and what
it returns is reported. `CHORD_PROBE_REPORT`
names where the report goes, defaulting to a file in the system's temp
directory; it is written as JSON, a step's own result beside the frames
found after it, and echoed to stderr too.

Further steps act on the window the way the system or another app would.
`window:float` raises it above other apps' windows without making the app
active, `window:at:<x>,<y>` moves it, `window:cover` lays a plain window of
the app's own over it and `window:uncover` takes that away,
`window:minimise` and `window:restore` send it to the Dock and back,
`window:hide` hides the app as Cmd+H does, and `window:state` reports
whether the app is active, whether the window is key, visible, covered or
minimised, whether its display is asleep, and which view holds the
keyboard.
`window:focus` makes the app active, for a run that needs the keyboard.
`shot:<tab id>` takes a tab's screenshot the way the agent's tool does and
reports its size in pixels, a digest of the file, how long it took and
when; two digests a moment apart tell a page that is painting from one
that is frozen. `quit` quits the app once the report is written.

The probe is meant to run while the person at the machine goes on working.
The app never makes itself active while it runs, but macOS still lets a
program started straight from a terminal become the active app. So the
debug binary is put in a bundle of its own and started through the system
with `open -g`, which leaves the app in front where it is. Pointing `HOME`
and `CFFIXED_USER_HOME` at a scratch folder keeps its settings, sessions
and browser data apart from the installed app's, and `TMPDIR` keeps its
screenshots there too. A `TAURI_CONFIG` given at build time is merged over
the app's configuration: here it points the debug build at the built
frontend on a port of its own and gives it a small window out of the way.
A list in it replaces the configured one, so the window is given whole.

```
SCRATCH=$(mktemp -d)
npm run build
TAURI_CONFIG='{"build":{"devUrl":"http://localhost:14431"},"app":{"windows":[{"title":"Chord Probe","width":706,"height":560,"minWidth":706,"minHeight":560,"x":800,"y":400,"focus":false,"titleBarStyle":"Overlay","hiddenTitle":true}]}}' \
  cargo build --manifest-path src-tauri/Cargo.toml

mkdir -p "$SCRATCH/Probe.app/Contents/MacOS" "$SCRATCH/home" "$SCRATCH/tmp"
cp src-tauri/target/debug/chord "$SCRATCH/Probe.app/Contents/MacOS/"
cat > "$SCRATCH/Probe.app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>chord</string>
<key>CFBundleIdentifier</key><string>local.scratch.workbench-probe</string>
<key>CFBundleName</key><string>Chord Probe</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST

npx vite preview --port 14431 --strictPort &
open -g -n \
  --env HOME="$SCRATCH/home" --env CFFIXED_USER_HOME="$SCRATCH/home" \
  --env TMPDIR="$SCRATCH/tmp/" \
  --env CHORD_PROBE_STEPS="$SCRATCH/run.steps" \
  --env CHORD_PROBE_REPORT="$SCRATCH/report.json" \
  "$SCRATCH/Probe.app"
# once the report is written
kill %1
```

A step file that ends with `quit` closes the app once the report is
written; `lsappinfo front` before and after the run shows whether the app
in front stayed there.
