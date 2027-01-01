# CI and releases

## What CI runs

On a pull request, the gate selects jobs by the files changed. These
include Rust, frontend, phone and wording checks. Most documentation
edits run only the wording check. The [manifest examples](testing.md#checking-documentation)
also trigger Rust checks. The README and app icon trigger frontend and
browser tests. Unclassified files trigger the full set of applicable jobs.

Pull requests run core tests on Linux and lint on macOS and Windows.
They skip the driver tier. CI also repeats eligible new or changed tests
[twenty times under load](testing.md#stress-on-pull-requests). Skipped
jobs count as passed for `CI passed` only when the gate permits skipping them.

The full run, which the queue makes, is the frontend checks with the unit and
browser tiers and the real app through the driver tier on Linux, with a
screenshot of the window kept as an artifact, and the core's format, lint
and tests on Linux and macOS. Pull requests merge through the merge queue,
which runs the same again on each group on top of main, with the core on
Windows as well, before the group lands; a release runs the core on
Windows too, with its tests split into two halves that run side by side on
two runners. The browser tests run in parts side by side, the Chromium
tests split over several runners and the WebKit tests on their own, each
part on two workers. The queue requires one check, `CI passed`,
which fails when any job failed or was cancelled. The core's tests run under
cargo-nextest, each test in its own process with a time limit, so a test
that hangs is killed and named in the log and a failure does not hide the
others. The driver tier on Windows takes far longer, so it runs before
every release, where a failure stops the build, or on request from the
Actions tab. The queue also checks that the organisation's signing
secrets reach this repository, so a grant lost on the organisation side
fails the next merge and not the next release; pull requests skip that
check, since a fork never sees secrets.

A push to main runs no tests, since the queue has already tested that
exact commit. It lints the core and builds its tests on Linux, macOS and
Windows, builds the real app and the daemon, and installs the frontend's
packages, then saves the caches that pull requests and the queue restore. A cache
is readable only from the branch that saved it and, when that is main, from every
other. The repository has 10 GB for all of them and drops the ones unused the
longest, so only runs on main save the build caches. `CI passed` on a push to
main says that those builds succeeded.
[Testing](testing.md) says what each tier covers.

## Cutting a release

Releases are GitHub Releases with the bundles attached: `.dmg` for both Mac
architectures, `.AppImage`, `.deb` and `.rpm` for Linux, `.msi` and an NSIS
installer for Windows. The macOS and Linux bundles carry the daemon for
their own kind of machine, which the hooks and the agents' tools run. The
daemons for other machines are attached beside the bundles.

1. Set the release version in the root npm package, both Tauri
   configurations and the Cargo manifests for the desktop, phone, core
   and link. Update the locks and the [protocol table](#the-protocol-between-the-desktop-and-the-daemon).
   Commit these changes together.
2. Tag the release commit with the version prefixed by `v`. For 1.0,
   the commands are `git tag v1.0.0` and `git push origin v1.0.0`.
3. After CI passes, the workflow checks the tag against those versions
   and creates the draft. The daemon builds run before the desktop
   bundles. Rerunning a failed upload replaces the affected attachment.
4. Read the draft, then publish it.
5. Put the release in the organisation's Homebrew tap. `scripts/cask.sh`
   with the version prints the cask for the app, and `scripts/formula.sh`
   the formula for the daemon, checksums included; they go in the tap as
   `Casks/chord.rb` and `Formula/chord-remote.rb`. Users
   then get the app with `brew tap elva-labs/elva` and
   `brew install --cask chord`, a remote machine gets the daemon
   with `brew install elva-labs/elva/chord-remote`, and both
   update with `brew upgrade`.

Running the workflow by hand from the Actions tab builds the same bundles
without touching releases; they are kept as workflow artifacts for a
fortnight.

## Pre-releases

The release workflow sets `VITE_CHORD_ACCOUNT=1` for prerelease tags.
Stable desktop releases omit [account sign-in](reference/settings.md#chord-account).
Only beta tags attach the [Android preview](#android-preview-builds).

A pre-release is a version with a suffix, `1.0.0-beta.1`, tagged
`v1.0.0-beta.1`. It is cut from main by the steps above, checked, built and
signed as any release is, and differs in three ways:

- Its draft is a GitHub pre-release. The latest release stays the last
  stable one, which is what the daemon's install script and the stable
  cask and formula serve.
- Two formats are left out, since neither can carry the suffix as the
  bundler writes it: the `.msi`, which takes numeric versions only, and the
  `.rpm`, whose version may hold no hyphen. Windows gets the NSIS installer
  and Linux the `.AppImage` and the `.deb`.
- The `.deb` carries the suffix, and dpkg orders it after the release with
  the same number. Going from `1.0.0-beta.1` to `1.0.0` with the package
  is a downgrade to it and has to be asked for as one.

The tap has a beta channel beside the stable one: the cask
`chord@beta` and the formula `chord-remote-beta`, a
formula's name having no room for `@beta`. The scripts print them when
given the channel, `scripts/cask.sh 1.0.0-beta.1 beta` for
`Casks/chord@beta.rb` and `scripts/formula.sh 1.0.0-beta.1 beta`
for `Formula/chord-remote-beta.rb`. A pre-release goes on the
beta channel only, and the scripts refuse to print it for the stable one.
A stable release goes on both, so nobody on the beta channel is left on a
pre-release of a version that has since been released.

`brew install --cask chord@beta` installs the pre-release and
`brew upgrade` follows the channel from there. It is the same app as the
stable one, with the same name, settings and stored state, so the two
casks cannot be installed together and each names the other as a conflict.
Moving between them is `brew uninstall --cask` of one and
`brew install --cask` of the other, which leaves settings and state where
they are. The same holds for the two daemon formulas.

The suffix is part of the version wherever versions are compared, in the
order semantic versioning gives: `1.0.0-beta.1` comes before `1.0.0`. A
daemon on another machine keeps a channel of its own, so a pre-release app
talks to a stable daemon across the protocol range. A daemon follows the
beta through the beta formula, through the install script with
`CHORD_VERSION=v1.0.0-beta.1`, or with
`chord-remote update --channel beta`.

A pre-release runs on the settings and state of the stable version and
hands them back to it, so a change to either follows three rules. Settings
and stored state only grow. A version ignores what it does not know in a
file it reads and does not reject the file. A change to the shape of
something stored says how the version before it reads the result.
A version that writes a JSON file it keeps the user's choices or work in
also keeps the keys it does not know, with their values untouched, at the
top of the file and inside the tables and entries it reads. Taking an
entry away takes all of it. A key a version stops reading is one it does
not know and stays in the file, so a version that retires a key goes on
reading it and writes it as absent. A list or a table in such a file is read one
entry at a time, so an entry of a later shape costs that entry and not the
file. A test holds the settings file as the last releases wrote it, with
content made up for it, and a change to the shape of a file adds one.

A phone job for opening an existing folder keeps the folder’s identity
together with the names shown to the person and their trust decision.
Older versions preserve the job as an unknown entry. Jobs for making
and cloning projects keep the folder identity alone.

The core keeps briefings separately by session token and conversation.
An earlier app ignores that record and reads the window's copy of pending
briefings in its usual format. It can send a briefing without updating
the core's record. On resuming a conversation with a pending briefing,
the core looks for the complete briefing at the start of a message in
that conversation's history. A match counts as receipt, even when the
agent assigned the message a different id. When only the end of the
history fits, the core assumes the missing beginning carried the
briefing to avoid sending it twice. When it cannot read the history
at all, the briefing stays pending. A receipt already recorded by the core
takes precedence over a pending copy in the window.

A move keeps its hold and queued messages separately from the desktop
snapshot. Earlier builds ignore those records and cannot enforce a hold.
They also ignore the optional transfer in the account's session record,
and the list there of the claims that carried a queue. When such a build
continues a held session, its queued messages stay on the source. A
waiting placement can carry a transfer in its continuation details.
Those details can also say whether a change of login starts a conversation
from notes. The desktop row keeps the same optional choice until its first
start. The row can also record that it resumed whole because notes were
turned off before it started. Older builds ignore these fields and the
separate record of move questions and failures. Without a choice, Chord
applies the usual rules for resuming a conversation. The local sync mirror
names the device ids this machine had before, which older versions preserve.

Chord keeps ACP command results beside the message queue, by harness
and conversation. Earlier versions ignore that record. During a move
the destination advertises support for command results in an optional
field. Without it, the source leaves results out of the transfer and
keeps them with a warning.

The desktop snapshot can include starters by conversation id. Older
versions ignore these and can replace the snapshot without them. The
desktop rebuilds the list from its own records. The local sync mirror
keeps the result of each starter check as an extra field that older
versions preserve. A recovered starter uses the account record's
existing starter field. An empty starter string marks an outside
agent and carries no folder name. Older readers accept the string.

The optional `remoteDetached` field in a desktop snapshot records
manual reopens by remote project, conversation id and token. An older
desktop ignores the field and can replace the snapshot without it.
The open row also carries the manual choice in its `detached` flag.

The session store's optional continuation table keeps ancestry and reversible
replacements independently of row and token versions. Empty entries record
intentional removals. Each entry is read separately; an entry of an unknown
shape is preserved without preventing other entries from being read. Unknown
fields within known entries survive updates. Older versions preserve the table
as an unknown top-level value. Recovery cache fields are preserved but unused.
Legacy records fill missing entries and cannot undo a stored removal. One
is stored without what the row took over, and the link a fresh run records
or its briefing proves replaces it. The rows joined by token alone are not
stored, so an older version lists them as separate rows.

Older versions preserve the optional desktop snapshot as an unknown
top-level key in the session store. They read their usual window copies
of the rows, marks and models, ignoring extra fields and trailing model
values. The optional `following` flag on a session row says another
window or device started its run on a remote machine. A version without
the flag reads the
row as its own and ignores a terminal's saved token.
A different run that rewrites the rows without a timestamp
identifies a return from one of those versions.

[The databases](#the-databases) have rules of their own.
A version that reads past what it does not know, as the account sync
reads the account's changes past kinds of record it does not know, notes
what it knew up to where it read, so a later version takes in what was
passed over. A version before it keeps the note as it came while it reads
on, so a note for an earlier point tells the later version to take in
everything again.

Pre-releases are cut from main. A fix that stable needs while main holds
work that is not ready for everyone goes on a branch from the last stable
tag and is tagged there.

A manual run of the workflow from a branch whose version carries a suffix
builds the pre-release bundles as artifacts, which is how a change to this
is tried out without a tag.

## The databases

The runs of teams, the notes sessions keep and the window's records are each
a database of Chord's own. The runs and the notes are used by every Chord on
the machine: the app, its daemon, and the tool server of each session. The
window's records are used by the app alone. An app that has been updated and a session
started before it have the same database open, and so do a pre-release and
the stable app.

A database has a numbered list of migrations, and its tables are what those
make when run in order on an empty one. Opening it runs those it has not
had, in one transaction, and records each in a table in the database. Two
processes that open it at once take turns, and a process that is stopped
midway leaves it as it was. Before a database with something in it is
changed, what it held is written beside it under its name with `.backup`
added, in place of the backup before. A migration that fails changes
nothing, and the message says so and names the migration.

The tables, columns and indexes are then compared with what the migrations
make. What is missing is added where that is safe: a table, an index, or a
column that may be empty or has a default. A database left by an unfinished
build comes right this way. Any other missing column is named in an error
when the database is opened. Whatever a database holds beyond what is
expected is left alone.

To change the tables:

- Add a migration with the next number to the database's list, in a file
  of its own named for the database, the number and the migration's name.
  One that has been released is never edited, since a database that had it
  does not have it again.
- Only add: a table, an index, or a column that may be empty or has a
  default. The version before goes on reading and writing the database, and
  its rows come without the new column, so the code reads a row that has
  only the default.
- Look before adding. The database may have been opened by a build from
  before the migration was finished. A migration changed before its release
  gets a new name, which makes it run again where the first attempt ran.
- A change that cannot be made by adding is marked as breaking. It raises
  the database's `user_version`, and a version that knows only a lower one
  refuses the database and says a later Chord kept it. Releases up to
  1.0.0-beta.22 check this for the runs and not for the notes. No other
  migration raises the number, so it says what a version must know to use
  the database and not how many migrations have run.
- When a release changes the tables, keep a copy of the database it makes,
  with a row in every table, with the ones the tests hold.

The core's tests bring the database of each release that changed its
tables, the runs since 1.0.0-beta.9 and the notes since 1.0.0-beta.6, to
the current tables and check that its rows are kept and that every table
can be written and read. They also hold a digest of each migration and of
the tables it leaves, so they fail when a migration is edited or the tables
change without a new one. The failure prints the line to record for a new
migration.

### The window's records

`window.db` keeps what the window remembers that grows with the user's
sessions, one text for each key. Only the main window of the installed app
uses it. A development window keeps everything in its own local storage.

A key found in local storage that belongs in the database is taken in when
the window starts. It is joined with what the database has, written there
with a digest of the text it came from, and removed from local storage once
the write is on disk. A start that was interrupted between these steps
finishes them at the next one, and the digest keeps a text from being taken
in twice. A text that does not parse gives way to one that does. When a
write fails, the window says so once and tries again while it is open. When
local storage refuses a small key, that key moves to the database too.

When the database cannot be read, the window asks three times, for about ten
seconds in all. It then starts without its records, says so, and marks the
run in local storage, where that run keeps what it writes. Such a run brings
no session back to its starter and changes no mark of whose a session is. The
next start that can read the database joins what the marked run wrote with
it, and replaces no record the database has.

A damaged database is set aside in the same folder as
`window.damaged-<time>.db`, and a new one is begun. The user is told once.
What each session started then comes back from the session store as below.
What only the database had, such as what sessions presented, does not. A
database that is gone, or cut to nothing, is begun anew in the same way, and
the user is told where the window had kept records before.

Each running copy of the app reads the database once, when its window
starts, and writes a changed key whole. Two copies open at once, such as a
pre-release beside the stable app, therefore overwrite each other's keys,
and the last one to write a key wins. Names and session tokens are safe in
the session store. What sessions presented, briefings and workflow runs are
not, so only one copy should be open at a time.

A version from before the database does not read it. It starts with the
sessions, names and tokens it gets from the session store, and with the
projects, layout and looks in local storage. It does not have what sessions
presented, briefings not yet delivered, the worktrees and workflow runs of
each starter, or the lists the session tools go by, so an agent cannot
reach the sessions it started before. What that version writes is joined in
when a version with the database runs again, and nothing in the database is
lost in between.

The list of what each session started decides which sessions an agent may
read, write to and stop. The sessions pane and the count of running sessions
go by the same list, for sessions on this machine and on others, so an open
session its starter cannot reach stands as a row of its own and is not
counted under the starter. A session started from another computer is drawn
by what its machine has on record, which gives no agent here control of it.

The session store keeps a mark beside each started session that says whether
it is still its starter's. The mark is taken away when the starter stops the
session or lets go of it, and when the user takes it up, which is to have it
open while no starter holds it. One the user took up is also marked as the
user's own and stays among their sessions after it closes. Where the list is
older than the marks, the marks win. Where the list is gone, it is filled in
from them. Links the core works out from its usage log only sort the history.

A version from before the marks does not write them, and removes the ones it
finds. Links that are missing from the list when such a version was the last
to run stay missing, also those a full local storage lost: nothing tells a
session whose link was lost from one the user has taken up since, so none is
handed back to an agent. An open one becomes the user's. A finished one is
still drawn in its starter's history, but the starter cannot read it, write
to it or resume it. The user can open it, and it is then the user's.

A link that is whole stands. Opening a linked session by hand leaves it its
starter's, also when that was done in a version that does not read the
database, whose tools called the session the user's. When a version with the
database runs again, the starter can read, write to and stop it as before.

## The protocol between the desktop and the daemon

The desktop and the daemon each speak a range of protocol numbers, the
newest and the oldest, and use the highest both speak, as
[remote](reference/remote.md#versions) describes. The number is the protocol's own,
not the app's version, and changes by these rules:

- Adding a method, an event, or an optional field to a request or an answer
  leaves the number as it is. Every caller of a method a peer may not have
  reads the error for an unknown method as "not there" and goes on without
  it.
- Changing what a method, an event or a field means or how it is shaped,
  or removing one, raises the number. The side that knows both numbers
  speaks the older one to a peer that knows only that.
- Until the first stable release, 1.0.0, each release speaks every number
  from the one the relay first shipped with, so any two releases that reach
  each other through the relay connect. From then on each release speaks
  every number of the last four releases.

The core's tests hold the last rule against a table of the releases and the
newest number each speaks. They also compare
the methods the daemon answers with a list kept beside them, so adding or
removing a method shows in review, where the first two rules are checked.

## Android preview builds

Each pushed beta tag builds the production arm64 Android APK and attaches
`Chord.Android.preview.<version>.arm64.apk` and its SHA-256 checksum to the
same draft as the desktop bundles. The desktop app links to the file of its
own version by the same rule for the name and for which versions have one, and
a test fails when the workflow and the rule part. The Android job waits for the checks and
the draft. A manual run builds, signs and checks the same APK, taking its
version from the manifests, and keeps it as an `android-preview` workflow
artifact for seven days without touching a release. Pull requests cannot
enter the Android job.
[Chord on Android](reference/phone.md) covers installing and updating it.

The Android version name is the full release version. Its version code is
`major × 10000000 + minor × 100000 + patch × 1000 + slot`, where beta N uses
slot N and stable uses 999. Major is at most 209, minor and patch at most
99, and beta N is 1 through 998. Other suffixes and numbers fail the build.
The largest code is 2099999999, below Android's 2100000000 limit. Rebuilding
a tag produces the same code; stable sorts after its last beta and before
the next patch's first beta. The phone's Cargo and Tauri versions are part
of the release tag check and must be bumped with the desktop's version.

The release retains the Android template's optimization. Keep rules cover
Rust's JNI calls, Tauri plugins and arguments, the TLS verifier and the
page's JavaScript bridge. Only the signing step receives the signing
secrets. It writes the PKCS12 in temporary storage on the runner
and removes it on exit. The signed APK must pass
`apksigner verify`, match the certificate exported from the configured key
alias, and have one signer. Its packaged manifest must have the production
identity, Android 11 minimum, no debugging, backup or cleartext traffic,
and only the permissions, services and receivers expected for the selected
build. Firebase builds must disable automatic messaging registration and
analytics collection, and keep Firebase's startup initialization so it is
ready when a message starts the app; when the phone registers for push is
in [Phone notifications](reference/phone.md#phone-notifications). Both
previews and pull request builds check that shrinking preserves the public
constructors the barcode reader and any included Firebase components need
at startup.

## Signing

A release is signed or it is not made: a tag whose build finds no
certificate stops before any bundle is attached, since an unsigned build
costs every user. macOS asks them to right-click and open the app the
first time, and asks again for the daemon the app puts in the home
directory, every time a new version puts a new one there, since the copy
keeps the quarantine flag the app came with; Windows shows a SmartScreen
warning. A manual run of the workflow keeps its builds as workflow artifacts.
The desktop builds can be unsigned when their secrets are missing; Android
builds always require signing.

- **macOS**: `MACOS_CERTIFICATE` (the Developer ID Application certificate
  as a base64 `.p12`) and `MACOS_CERTIFICATE_PASSWORD` sign the app and
  the daemon it carries, with `MACOS_SIGN_IDENTITY` naming the identity or,
  left empty, the one Developer ID Application identity in the certificate;
  `NOTARY_KEY` (an App Store Connect API key, as the PEM or base64 of it),
  `NOTARY_KEY_ID` and `NOTARY_ISSUER_ID` notarize it. These are the
  organisation's secrets, shared with its other apps: an organisation owner
  grants them to this repository under the organisation's Actions secrets;
  CI fails on the next push when they stop reaching it, and a tag build
  fails before building if they are missing on the day. With the
  certificate alone the app is signed but not notarized. A manual run of
  the release workflow from the Actions tab builds signed bundles as
  workflow artifacts without touching releases, which is how a change to
  the secrets is tried out.
- **Android**: `ANDROID_KEYSTORE` is the release key as base64 PKCS12,
  `ANDROID_KEYSTORE_PASSWORD` its store and key password, and
  `ANDROID_KEY_ALIAS` its private key alias. A beta release or manual build
  fails if any is missing. Keep the same key for updates over installed previews.
- **Firebase Cloud Messaging**. Store the complete text of each Firebase
  Android app’s `google-services.json` as a repository Actions secret.
  `ANDROID_GOOGLE_SERVICES_JSON` selects the production project for
  `com.elvalabs.chord`. Without it, Android previews omit messaging.
  `ANDROID_GOOGLE_SERVICES_JSON_DEV` is the development project’s file for
  `com.elvalabs.chord.dev`. Select the Firebase option when running CI
  manually, and give it the https address of the account service's
  development stage, to download the debug-signed arm64 APK from the
  `phone-firebase-dev` artifact. That option requires the development
  secret and the address, which the APK talks to. Each build removes its
  configuration file on exit. The APK contains the client configuration.
  Never use a service account key.
- **Windows**: a code-signing certificate through the Tauri bundle
  configuration or Azure Trusted Signing. Not wired yet.

## The casks and formulas under the app's earlier name

Keep the Homebrew renames for both channels. A cask conflicts with the
other channel and its earlier name. Listing its own previous name as a
conflict would prevent a user from upgrading.

For the stable release, publish both channels at the stable version.
Update the tap in one commit so Homebrew sees the replacements and
renames together.

- Replace `Casks/agent-workbench.rb` with `Casks/chord.rb` and
  `Formula/agent-workbench-remote.rb` with `Formula/chord-remote.rb`.
- Add `"agent-workbench": "chord"` to `cask_renames.json` and
  `"agent-workbench-remote": "chord-remote"` to `formula_renames.json`.
  Preserve the beta entries.
- Run `chord-remote migrate` on an upgraded server to bring over the
  daemon’s data. See [remote installation](reference/remote.md#setting-up-a-server).

Include the following upgrade instructions in the release notes.

- On macOS the app's tile in the Dock points at the app it was pinned
  from, so after the move it is pinned again. A Mac that has the app from
  a disk image keeps the copy under the earlier name beside the new one;
  quit it and delete it before opening Chord, which does not open while
  that one is.
- On Windows the setup installer runs the old install's uninstaller, which
  takes its shortcuts away and unpins them from the taskbar and Start, so
  Chord's shortcut is pinned again.
- On Linux the package is `chord` where it was `agent-workbench`: the
  bundler names it after the product. Chord's package conflicts with,
  replaces and provides `agent-workbench`, and its rpm obsoletes it, so
  installing it takes the old package out. The desktop entry takes the
  new name too, and GNOME's and KDE's favourites name the entry, so a
  favourite of the app is added again.

## The bundle identifier

The identifier is `com.elvalabs.chord`, the one the phone apps use. Up to
1.0.0-beta.26 it was `com.elva-labs.agent-workbench`. What an update across
that change brings over, and what macOS asks again, is in
[settings](reference/settings.md#an-install-from-before-the-identifier-comelvalabschord).
The packaging keeps an update from going in beside the earlier app:

- On Windows the setup installer finds an install by the product's name and
  the publisher's, and Tauri takes a publisher that is not set from the
  identifier. The publisher is therefore set, to `elva-labs`, and the MSI's
  upgrade code is too. Neither may change: an update would then miss the
  folder the user chose, or install a second copy. The setup installer also
  gives the shortcuts it finds the new identifier, since Windows shows an
  app's notifications only where its Start menu shortcut carries it.
- On Linux the package's name has nothing of the identifier. The polkit
  actions are `com.elvalabs.chord.show-account-key` and
  `com.elvalabs.chord.add-phone`, in a file of the identifier's name, and
  the package manager removes the earlier file as it upgrades the package. A
  polkit rule an administrator wrote for an earlier action has to name the
  new one.
- On macOS the casks' `zap` deletes what both identifiers kept.

The names of the keychain items and of the background service that
`chord-remote` installs are not made from the identifier, and stay as they
are so that what is kept under them is found.

## The repository's earlier address

Keep the earlier address, `elva-labs/agent-workbench`, free. Installed
casks, formulas and daemon installers rely on GitHub redirecting downloads
to `elva-labs/chord`. Reusing the name would send those requests to a
different repository. Chord also updates the saved plugin source
`elva-labs/agent-workbench-plugins` to `elva-labs/chord-plugins`.
