# Projects on other machines

Open a project on another computer and run sessions where the files live.
Both computers need the same [Chord account](reference/settings.md#chord-account).
The stable desktop build has no sign-in controls. Use a beta or development
build with account access.

## Using another desktop

1. On the computer with the project, open **Settings** › **Your machines**.
   Turn on **Use this machine from my others**. This lets your other devices
   run commands here. Leave Chord running.
2. On the second computer, pick the online computer in the
   [sessions pane](reference/sessions.md#sessions-on-other-machines).
3. Choose **Open a folder** and select the project. You can also choose
   **New project** or **Clone a repository** on supported hosts.

To run the work on this computer instead, [move the session here](reference/sessions.md#moving-a-session-here).

## Setting up a server

To run sessions without a desktop window, install Chord’s server program.
For a matching prerelease, copy the command from **Settings** ›
**Your machines** › **A server**. For the stable version with Homebrew, run

```sh
brew install elva-labs/elva/chord-remote
chord-remote sign-in
```

See [server setup](reference/remote.md#setting-up-a-server) for the install
script and sign-in steps. For connection trouble, check
[versions](reference/remote.md#versions) and
[reconnection](reference/remote.md#when-the-connection-goes-away).
