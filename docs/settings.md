# Settings

Open **Settings** with Cmd+, on macOS or Ctrl+, on Windows and Linux.
To jump to a setting, open the command palette with Cmd+Shift+P or
Ctrl+Shift+P and type at least two letters of its name. See
[finding a setting](reference/settings.md#finding-a-setting).

![The settings over the window, open on the appearance settings.](settings.png)

## Appearance

Use **Light or dark** to follow the desktop or choose a fixed appearance.
**Look** controls the shape and typography of the window. **Colour** lists
the built-in palettes and your own themes. Each keeps its own
[background](reference/settings.md#background) and [card
transparency](reference/settings.md#cards).

- **Compact window** hides the sessions pane until you move the pointer
  to the left edge or use a [shortcut](reference/layout.md#compact-mode).
- **Wrap long lines in the editor** keeps long lines in view.
- **Conversation text size** applies to all conversations.
- **Terminal font** also sets the editor font. **Interface font** sets
  the font for the rest of the app.

See [Appearance](reference/settings.md#appearance) for the controls and
[Colour](reference/settings.md#colour) for custom themes.

## Custom styles

A stylesheet of your own, `user.css` beside the settings file, laid over the app's own. It can restyle anything, and it cannot load anything from outside. If it makes the app hard to use, Turn Off Custom Styles in the app's menu switches it off. See [custom styles](reference/settings.md#custom-styles) for what to aim it at.

## Sessions

Choose **In Chord** or **In a terminal** for each harness that offers both.
[Sessions](reference/sessions.md#sessions-in-chord) explains the difference.
**Use defaults** clears the starting choices for a harness.

- **Let sessions talk to Chord** enables [hooks](reference/settings.md#live-updates).
  Expand **By project** for exceptions.
- **Keep notes** lets a long conversation [continue from its notes](reference/sessions.md#going-on-from-the-notes).
- **Agents and teams** controls the **Agents** tab and the roles offered
  in the composer.
- **Ask before a session starts another** defaults to **Outside its project**.
  Choose **Every time** to review starts in the same project too.

See [Sessions settings](reference/settings.md#sessions) for Claude Code
compaction, step lists and when inactive projects fold.

## Agents

An agent is a role: a title, a description whose first line is what lists show, and the model, effort and whether it reads only. The Agents tab lists your teams first, then the agents Chord ships, which you can change and reset, then your own, which you make, change and remove there, and under them the agents you installed for Claude Code, Codex or Antigravity CLI, read from where those keep them and never written. Your own Antigravity CLI agents run as themselves, with their own tools, servers and model; a project's are told to the session instead. See [agents](reference/settings.md#agents).

## Workflows

A workflow names the model a session starts on, and the models it may hand work and review to. The roles are fixed: the orchestrator you talk to, workers that do a piece of work, and reviewers that check it. Each project can follow a workflow of its own. Workflows are kept in the settings file, with no tab of their own: the window offers teams in their place. While agents and teams are off, a project that follows a workflow in the file starts new sessions under it. While they are on, a project's workflow is ignored for a new session and nothing offers one to pick; a session already under one keeps it. See [workflows](reference/settings.md#workflows) and [orchestrator](orchestrator.md).

## Teams

Create a team in **Agents**, choose its lead, assign work and set
approvals. Pick the team in the composer before the first message.
See [teams](teams.md) and [team settings](reference/settings.md#teams).

## Setup

Check which harnesses and Git Chord found, their versions and harness
sign-ins. After installing a program, choose **Check again**.
Use **Added harnesses** to review and enable a [manifest](manifests.md).
See [Setup](reference/settings.md#setup) for sign-in and the welcome screen.

## Chord account

The stable release has no Chord account sign-in. Beta builds, the
development server and builds made with `VITE_CHORD_ACCOUNT=1` offer it.
In those builds, sign in with GitHub to sync appearance, agents and
preferences. Review [changes from other machines](reference/settings.md#chord-account)
before accepting them.

## Your machines

With a signed-in account, [Your machines](reference/settings.md#your-machines) lists the computers, servers and phones on your Chord account. Rename one, remove another, see what is running or [add a phone](reference/settings.md#adding-a-phone). **Use this machine from my others** lets them see sessions and run commands here. Access starts off for each account. Signing out closes it until you sign back in to that account.

## Harnesses

### Accounts

Use [Accounts](reference/settings.md#accounts) to combine harness logins.
For example, Work and Personal can use separate Claude Code logins and
share the same Codex login. Running sessions keep their original login.

### Which account

Choose an account for **Every project**, set exceptions under **By project**
and choose one for **Chats**. See [Which account](reference/settings.md#which-account).

### Command review

Command review applies to conversations with added harnesses in Auto. Choose the machine when several are available. Ask me sends no command to a model. Choose a model or Automatic to review commands the rules cannot settle. Automatic asks you until a model is recommended. See [command review](reference/settings.md#command-review).

## Plugins

Use **Add a source…** for a repository or local directory. Review each
plugin before turning it on. See [plugin sources](plugins.md#where-plugins-come-from).

## Keys

The whole table of shortcuts, with **Default** and **Vim** presets and room for your own. A shortcut may take two steps, as Ctrl+X then S sends the messages waiting in a session now. A shortcut changed from its preset shows Reset, and Reset all shortcuts puts the preset back. See [focus](focus-model.md).

## Notifications

While the window is in the background, a system notification says when a session starts waiting for you or asks you something. A chime can go with it. Notifications are on and the chime off to begin with. Hints turns off the lines that tell now and then of something Chord can do. See [notifications](reference/settings.md#notifications).

## An agent changing them

An agent can ask to change the settings when you ask it to, such as a darker look or a shortcut of your own. Each change is put to you over the window first, from what it is to what it would be, and nothing changes unless you choose Allow. It can also add or change a harness manifest you ask for, shown to you whole with the commands it runs, and written off: turning it on stays your step. The hooks, plugins, accounts, notifications, what is asked before a session starts and the notes, list tools and agents switches are yours alone to change. See [an agent changing them](reference/settings.md#an-agent-changing-them).

## Where they are kept

In `settings.json` under `~/.chord`. An edit to the file reaches an open window at once. See [where they are kept](reference/settings.md#where-they-are-kept).
