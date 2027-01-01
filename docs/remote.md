# Projects on other machines

Open a project on another computer and run sessions where the files live.
Both computers need the same [Chord account](reference/settings.md#chord-account).

After an update, Chord trusts the first verified device list as it stands.
A key change hidden by the service goes unnoticed until Chord sees it.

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

For a matching prerelease, copy the command from **Settings** ›
**Your machines** › **A server**. For the stable version with Homebrew, run

```sh
brew install elva-labs/elva/chord-remote
chord-remote sign-in
```

When `chord-remote status` says it cannot verify a new account key, run
`chord-remote sign-in` again and approve the code on another computer.

See [server setup](reference/remote.md#setting-up-a-server) for the install
script and sign-in steps.
