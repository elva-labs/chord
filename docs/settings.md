# Settings

Open **Settings** with Cmd+, on macOS or Ctrl+, on Windows and Linux.
To [find a setting](reference/settings.md#finding-a-setting), press
Cmd+Shift+P or Ctrl+Shift+P and type at least two letters of its name.

![The settings over the window, open on the appearance settings.](settings.png)

## Appearance

Choose **Light or dark** to follow the desktop or stay in one mode.
**Look** changes the window’s shape and typography. Use
[Colour](reference/settings.md#colour) to select a palette or custom theme.
Each theme keeps its own [background](reference/settings.md#background)
and [card transparency](reference/settings.md#cards).

**Terminal font** also sets the editor font. Use **Interface font**
for the rest of the app.

## Custom styles

Put your stylesheet in `~/.chord/user.css` and turn on
[Custom styles](reference/settings.md#custom-styles). Chord suspends the
stylesheet while Settings is open. To recover from an unusable style,
choose **Turn Off Custom Styles** from the app menu.

## Sessions

Under **Run**, choose [In Chord](reference/sessions.md#sessions-in-chord)
for a conversation or **In a terminal** for the harness’s own interface.
**Use defaults** clears the harness’s starting choices.

- **Let sessions talk to Chord** enables [hooks](reference/settings.md#live-updates).
- **Keep notes** lets a long conversation [continue from a briefing](reference/sessions.md#going-on-from-the-notes).
- **Agents and teams** shows the **Agents** tab. Turn it off to choose
  [workflows](reference/settings.md#workflows) instead.
- Set **Ask before a session starts another** to **Every time** to review
  starts even in the same project.

## Other settings

| To | Open |
| --- | --- |
| Detect a newly installed harness | [Setup](reference/settings.md#setup) › **Check again** |
| Create a role or [team](reference/settings.md#teams) | [Agents](reference/settings.md#agents) |
| Group harness logins | **Harnesses** › [Accounts](reference/settings.md#accounts) |
| Choose logins for projects and chats | **Harnesses** › [Which account](reference/settings.md#which-account) |
| Review commands for an added harness | **Harnesses** › [Command review](reference/settings.md#command-review) |
| Enable a plugin or add a source | [Plugins](reference/plugins.md#where-plugins-come-from) |
| Change a shortcut or switch to **Vim** | [Keys](reference/focus-model.md) |
| Change alerts, sound or hints | [Notifications](reference/settings.md#notifications) |

You can also ask an agent to adjust the appearance or a shortcut.
Review the [proposed change](reference/settings.md#an-agent-changing-them)
and choose **Allow** to apply it.

## Chord account

The stable release has no account sign-in. In a [build with account access](reference/settings.md#chord-account),
sign in with GitHub to [sync preferences](reference/settings.md#reviewing-changes-from-other-machines).

Use [Your machines](reference/settings.md#your-machines) to rename a
computer or [add a phone](reference/settings.md#adding-a-phone).
**Use this machine from my others** lets your devices run commands here.
It starts off.
