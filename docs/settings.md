# Settings

<kbd>Cmd</kbd><kbd>,</kbd> opens the settings (<kbd>Ctrl</kbd><kbd>,</kbd> on Windows and Linux). A choice applies at once, and every window on the machine follows it. Each setting is its name, its control and at most one short line, and one you have changed shows Reset beside it. The command palette finds a setting by its name and opens the settings at it; see [finding a setting](reference/settings.md#finding-a-setting). The [settings reference](reference/settings.md) describes each one in full.

![The settings over the window, open on the appearance settings.](settings.png)

## Appearance

Light or dark is system, light or dark. System follows the desktop. The Appearance tab also holds the look, the colour, the compact window, wrapping of long lines in the editor, the text size of conversations and the two fonts, then the background image, which opens in place, and custom styles.

## Theme

The look: modern, with rounded cards in a sans, or terminal, with square boxes in mono. Both use the same colours. <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>T</kbd> cycles through them. See [theme](reference/settings.md#theme).

## Font

The terminal and the editor draw in one family, the rest of the app in another, each the system's own to begin with. The terminal can have IBM Plex Mono or JetBrains Mono, and the interface IBM Plex Sans or Inter. See [font](reference/settings.md#font).

## Conversation text size

From 90 to 200 % of the usual size, one choice for every conversation. The zoom shortcuts step it as well. See [conversation text size](reference/settings.md#conversation-text-size).

## Colour

Five palettes, teal, indigo, amber, rose and mono, and after them themes of your own, which an agent can make for you. See [colour](reference/settings.md#colour).

## Background

A colour, or a gradient of up to three, behind the window's chrome, picked on a colour pad. Each palette and theme keeps its own. See [background](reference/settings.md#background).

### Cards

How much of the background shows through the panes as well, none to begin with. See [cards](reference/settings.md#cards).

## Custom styles

A stylesheet of your own, `user.css` beside the settings file, laid over the app's own. It can restyle anything, and it cannot load anything from outside. If it makes the app hard to use, Turn Off Custom Styles in the app's menu switches it off. See [custom styles](reference/settings.md#custom-styles) for what to aim it at.

## Live updates

Let sessions talk to Chord, in the Sessions tab. Off, the app learns what a session is doing by watching its files. On, it does through the harness's [hooks](hooks.md), which keep the session's row more exact and give the session the app's tools. A fresh install has it on. A project can go the other way from the rest, under By project. See [live updates](reference/settings.md#live-updates).

## Sessions

- **Run**, for each harness, Claude Code, Codex or Antigravity CLI: In Chord, a conversation the window draws, or In a terminal, the harness's own interface. In Chord to begin with on a new install. [Sessions](sessions.md#sessions-in-chord) says what the difference is.
- **Start on**, for each harness: the model, effort and mode you last chose for it. Use defaults puts back the harness's own.
- **Ask before a session starts another**: Outside its project to begin with, so a session may start one in its own project without asking. Every time puts every start to you. You can remove a [saved answer](reference/settings.md#sessions) below this choice.
- **Keep listed**: how long past sessions stay listed, forever, 30 days, 7 days or 1 day. Older ones are still there to resume behind the project's Earlier line.
- **Claude Code context**: the tokens of context at which Claude Code sessions compact. Compact my sessions at is for those you start yourself, empty to begin with, which leaves it to Claude Code. Compact started sessions at is for those another session starts, empty to begin with too, which is 300,000. A figure runs from 100,000 to 1,000,000, and None leaves it to Claude Code. A session takes it when it starts or is resumed, and a conversation running in Chord with the next message sent to it while it rests, when Claude Code is started again on the same conversation.
- **Fold inactive projects after**: 1 day, 7 days, 30 days or never, 7 days to begin with.
- [**Let Claude Code list its steps**](reference/settings.md#let-claude-code-list-its-steps) gives newer models the list tools when a conversation starts or resumes. On to begin with.
- **Keep notes**: on to begin with. Off, a session is not asked to keep notes, and a conversation is always resumed whole rather than going on from its notes. One too large for the model is left to the harness's own compaction.
- **Agents and teams**: on to begin with. Off, nothing offers an agent, a team or an approval: the composer has no agent chip, the Agents tab is gone, and a session cannot start another as an agent. A team's run already going on stops holding anything until they are on again, so work it held goes through. Workflows are offered for new sessions only while agents and teams are off.

A remote machine follows these switches. None deletes anything. Turned on again, the notes, agents, teams and runs are all as they were.

See [sessions](reference/settings.md#sessions).

## Agents

An agent is a role: a title, a description whose first line is what lists show, and the model, effort and whether it reads only. The Agents tab lists your teams first, then the agents Chord ships, which you can change and reset, then your own, which you make, change and remove there, and under them the agents you installed for Claude Code, Codex or Antigravity CLI, read from where those keep them and never written. Your own Antigravity CLI agents run as themselves, with their own tools, servers and model; a project's are told to the session instead. See [agents](reference/settings.md#agents).

## Workflows

A workflow names the model a session starts on, and the models it may hand work and review to. The roles are fixed: the orchestrator you talk to, workers that do a piece of work, and reviewers that check it. Each project can follow a workflow of its own. Workflows are kept in the settings file, with no tab of their own: the window offers teams in their place. While agents and teams are off, a project that follows a workflow in the file starts new sessions under it. While they are on, a project's workflow is ignored for a new session and nothing offers one to pick; a session already under one keeps it. See [workflows](reference/settings.md#workflows) and [orchestrator](orchestrator.md).

## Teams

A team names who leads, who plans, who builds, the agents a lead may call and the approvals their work needs: which agent approves the plan before building, or the change before handing over, and on which paths. You make and change them on the Agents tab, where a team reads as its flow from Lead to Hand over, and start a session as a team's lead from the composer. Chord ships Solo with a review, Ship with checks and Quick fix, and a settings file from before teams gets a team for each of its workflows, except those equal to one Chord ships, and its workflows stay as they were. See [teams](teams.md) and [teams in the settings file](reference/settings.md#teams).

## Setup

What Chord found on the machine: Claude Code, Codex and Antigravity CLI, one of which it needs, and git, each looked for on the login shell's PATH with its version, and whether each agent is signed in. An Antigravity CLI too old for Chord's conversations says so. What is missing shows how to install it, and Check again reads the shell afresh, so a program installed meanwhile is found. A session that cannot start for want of its agent links here. The same checks open in the welcome at the first launch, and at a later one that finds no agent; Show welcome opens it again, and About opens from the app menu, or the menu button on Windows and Linux. Nothing the checks do spends usage or reaches the network. Added harnesses lists the manifest files in `~/.chord/harnesses`, each with the commands it runs, a switch that is off until you turn it on and takes effect at once unless a session uses that harness, and Remove; one whose program is not on this machine has no switch until it is installed, as [adding a harness by manifest](manifests.md) explains. With a Chord account the files sync to your other machines and arrive off on each, and Remove removes one everywhere. See [setup](reference/settings.md#setup).

## Chord account

An optional account, signed in with GitHub, that keeps your look, agents and preferences in step on every machine you sign in on, encrypted on the machine before they leave it. It shows only in a development build, a beta build and a build made with `VITE_CHORD_ACCOUNT=1`. The Chord account tab, at the foot of the Settings sidebar, holds the account, the changes from other machines that wait for your yes, a switch for each part of what syncs and requests from computers and phones to join; the mark at the right end of the status bar shows where the sync stands. The welcome asks you to sign in until you do or put it off once, a machine that went through the welcome before included. The first machine makes the account key, which opens what syncs, and asks you to save it; another machine joins with a code approved on a machine that is signed in, or with the key. The tab shows the key after the system asks who is there, and can make a new one. It also signs every machine out, exports what the account holds as one zip, and deletes the account after the GitHub login is typed. See [Chord account](reference/settings.md#chord-account).

## Your machines

[Your machines](reference/settings.md#your-machines) lists the computers, servers and phones on your Chord account. Rename one, remove another, see what is running or [add a phone](reference/settings.md#adding-a-phone). **Use this machine from my others** lets them see sessions and run commands here. Access starts off for each account. Signing out closes it until you sign back in to that account.

## Harnesses

### Accounts

An account chooses a login for each harness. Work and Personal can use separate Claude Code logins and share Codex’s Default login, or the other way round. Sharing copies the directory choice; later edits leave the other account unchanged. Add starts on Default for every harness, and a saved account uses at least one nondefault login. Edit changes new sessions; running and past sessions keep their login. Removing an account deletes no logins or conversations. Directory choices from another machine need approval before they apply. See [harness accounts](reference/settings.md#accounts).

### Which account

Choose one account for every project and expand By project to give a project its own. See [Which account](reference/settings.md#which-account).

### Command review

Command review applies to conversations with added harnesses in Auto. Choose the machine when several are available. Ask me sends no command to a model. Choose a model or Automatic to review commands the rules cannot settle. Automatic asks you until a model is recommended. See [command review](reference/settings.md#command-review).

## Plugins

Sources of plugins, with a switch for each plugin. Every plugin is off to begin with. See [plugins](plugins.md).

## Keys

The whole table of shortcuts, with two presets and room for your own. A shortcut may take two steps, as Ctrl+X then S sends the messages waiting in a session now. A shortcut changed from its preset shows Reset, and Reset all shortcuts puts the preset back. See [focus](focus-model.md).

## Notifications

While the window is in the background, a system notification says when a session starts waiting for you or asks you something. A chime can go with it. Notifications are on and the chime off to begin with. Hints turns off the lines that tell now and then of something Chord can do. See [notifications](reference/settings.md#notifications).

## An agent changing them

An agent can ask to change the settings when you ask it to, such as a darker look or a shortcut of your own. Each change is put to you over the window first, from what it is to what it would be, and nothing changes unless you choose Allow. It can also add or change a harness manifest you ask for, shown to you whole with the commands it runs, and written off: turning it on stays your step. The hooks, plugins, accounts, notifications, what is asked before a session starts and the notes, list tools and agents switches are yours alone to change. See [an agent changing them](reference/settings.md#an-agent-changing-them).

## Where they are kept

In `settings.json` under `~/.chord`. An edit to the file reaches an open window at once. See [where they are kept](reference/settings.md#where-they-are-kept).

## An install from before Chord

Chord was called Agent Workbench before 1.0. On its first start it moves the earlier name's `~/.agent-workbench` folder to `~/.chord`, and renames what it had written under the earlier name, and lists every file it changed in `~/.chord/migration.md`. See [an install from before Chord](reference/settings.md#an-install-from-before-chord).

The first start after an update from 1.0.0-beta.26 or older also brings over what the window kept, since the app's identifier is another one. On macOS the system then asks again for some of what it had allowed. See [an install from before the identifier com.elvalabs.chord](reference/settings.md#an-install-from-before-the-identifier-comelvalabschord).
