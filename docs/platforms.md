# Platforms

The app runs on macOS, Linux and Windows. The core has no platform-only
paths that matter to the panes; what differs is the window, how harnesses are
started, and what the platform will not say.

## macOS

The window has no title bar. The traffic lights sit in the sessions pane's
header row, placed by the app, and the folded column is wide enough to hold
them; [layout](reference/layout.md#the-windows-own-chrome) has the details.
Following a session into a worktree reads the process's working directory
through the kernel's process information. The embedded browser has all of
it here: tabs, and the tools an agent reads and drives a page with alike.
See [browser](browser.md).
Each notification carries an identifier of the app's own, so the app can
take it away or tell which was clicked: a click brings the window forward
at what it was about, and the app takes it away once that is over. None
shows as a banner while the window is the one in front, and those an
earlier run left are taken away at launch. The app first reaches the
system's notification centre with its first notification, which is when
macOS asks a new user whether to allow them, or at launch when an earlier
run left some. This needs the app run from its
bundle; a development build shows its notifications as the Terminal's and
leaves them be.

The system's emoji palette opens from More emojis…, the last row of the composer's emoji menu, and what is chosen goes in at the caret. Windows and Linux have no way for an app to open theirs, so the row does not show there; the emoji menu itself works on every platform.

## Linux

WebKitGTK renders the window. Building needs the WebKitGTK development
package and the few libraries Tauri lists for AppImage bundling; the driver
tier needs the WebKitGTK WebDriver package and `tauri-driver`. The window is
undecorated and the app draws its own controls. A process's working
directory comes from procfs. A browser tab opens, navigates and closes
through WebKitGTK, in a layer the app lays over its own page, and gives
Escape and the app's shortcuts back, but the tools that read or drive its page
are not supported there. A notification is shown and left: a click on it
does what the desktop does, and the app does not take it away.

## Windows

WebView2 renders the window, undecorated, with app-drawn controls. Harnesses
installed by npm are `claude.cmd` and `codex.cmd`. The core reads such an
npm shim for the script it wraps and runs that script with node, with no
command interpreter between, so each argument arrives as given. Any other
`.cmd` or `.bat` runs through `cmd /c`, its whole line handed over in a
variable that the interpreter expands once and with delayed expansion off,
and each argument quoted so that the interpreter reads none of its
characters as syntax and the program reads the argument back as given. The
interpreter clears that variable before the script runs, so nothing the
script starts inherits it. An argument holding a line break, or a line past
the 8191 characters the interpreter takes, is refused there. A script that
turns on delayed expansion itself expands `!VAR!` in its arguments, and a
program it runs that reads its line by older rules than node's and Rust's,
or through the ANSI entry points, can split an argument holding a quote
differently. A project path is handed
to it in the plain form, since `cmd` refuses the verbatim `\\?\` form and
would start the harness in the Windows directory. `cmd` ends a command at
its first line break, so a
workflow's instructions reach Claude Code by file, and a Codex session under
a workflow is refused there; see [harnesses](adapters.md#under-a-workflow).
Nothing is installed for Antigravity CLI there, so its terminal sessions are
not heard to end and do not follow a workflow; see [harnesses](adapters.md#antigravity-cli-in-a-terminal). The
hooks run under Git Bash, which Claude Code needs there anyway. Following a session into a worktree is not implemented, so
the changes pane stays on the project. The driver tier attaches to a running
app rather than launching one; [testing](testing.md) says why. A browser
tab opens, navigates and closes through WebView2, but its back and forward
buttons stay usable, a page keeps every key typed into it, and the tools
that read or drive its page are not supported. A notification is shown and
left, as on Linux.

## Opening folders from a terminal

On macOS the Homebrew cask puts `chord` on the PATH. `chord` opens the folder
the terminal is in as a project, and `chord <folder> ...` the folders it names.
It hands them to the app through `open`, so the system starts the app when
it is not running and sends them to it when it is. Folders named to
`open -a "Chord"` arrive the same way. `chord --version` prints the
version of the app it belongs to, and `chord help` how it is used.

One copy of the app runs at a time, as two would resume the same sessions and
what the open window keeps would no longer be saved. The system goes to the
running copy by itself, but starts another for `open -n`, for the program
inside the app bundle run directly, and for an app that was updated while it
was open. That copy waits for the one before it to end: ten seconds, or
thirty-five from when the one before it left the Dock to stop its sessions.
If the other is still there the new copy ends. Opened by the system, it
brings the running one to the front, and shows a dialog when that one is
still quitting or when it was given folders, which it names and does not
open. Close the dialog before opening Chord again: until then the system
sends what you open to the copy that shows it. Run directly, the new copy
prints that Chord is already open and exits with an error.

The program inside the bundle answers `--help` and `--version` without
starting the app, as the app's program does on Linux. On Windows it exits
without printing them.

On Linux and Windows the app takes folders as arguments. Started again while
it runs, it hands its folders to the running app, which comes to the front,
and exits. Debug builds do not: they have the installed app's identifier,
and would hand themselves over to it.

Either way the folders open after the projects the window had last time,
and the last one named is left in front. A folder already open is brought
forward rather than opened twice.

## Remotes

A project on another machine runs the daemon there. Builds ship for Linux
x86_64 and aarch64 and both macOS architectures. On Linux and macOS the
daemon keeps its sessions running when the connection drops; on Linux that
takes lingering, which `chord-remote sign-in` asks to turn on, and Windows
has no such daemon. See [remote](remote.md#the-daemon-that-stays).
