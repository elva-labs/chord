# <img src="docs/app-icon.png" width="36" height="36" alt="" align="top"> Chord

**Run Claude Code, Codex and Antigravity CLI side by side, from your desktop and your phone.** Your agents work with your own login, settings and tools. Chord shows what they do, tells you when they need you, lets them use the app too, and keeps long work from eating your tokens.

![Chord in three looks: every session in a list, a conversation, and a diff. A phone in front shows an agent asking to run a command.](docs/hero.png)

<a href="https://github.com/user-attachments/assets/561c3ff5-d3db-4dda-a703-20f530d15987"><img src="docs/film.png" width="480" alt="Watch the one-minute film about Chord."></a>

```
brew tap elva-labs/elva
brew install --cask chord@beta
```

[Downloads for macOS, Windows, Linux and Android](https://github.com/elva-labs/chord/releases)

## Agents that show you what they mean

Ask where something happens and the file opens at that line. Ask how it works and you get a diagram. An agent building a web page opens it beside you and clicks through it to check its own work.

![An agent opens a file at the lines it means, draws a diagram, then tries the page it built in the browser.](docs/agent-uses-the-app.gif)

## Take your work with you

Your phone shows the same sessions as your computer. Answer a question, allow a command or start something new from wherever you are.

![A session on the desktop asks to run a command, a tap on the phone allows it, and the work goes on.](docs/answer-from-the-phone.gif)

## Every machine you have, private to you

Work on your laptop, your desktop or a server with no screen, all from one window. Run `chord-remote` on the server, sign it in, and its projects sit beside your local ones.

You own your data. What passes between your machines is end-to-end encrypted, and so is what your account keeps, so only you can read it. The account is optional, and you can export or delete everything in it whenever you like.

![A server signs in from its terminal and is approved in Chord. A session then runs on it from the desktop.](docs/your-server-in-chord.gif)

[Set up a server](docs/remote.md#setting-up-a-server) · [What is encrypted](docs/reference/phone.md#privacy)

## Your tokens go to the work

Long conversations are expensive to come back to, because the agent reads everything again. In Chord, agents keep notes as they go. Come back after lunch and a big conversation carries on from its notes, with the decisions and open questions in place.

An agent can also hand a job to the harness and model that suit it: a big model plans, a small one does the lookups, and work can go to Codex while Claude leads. Each helper reports back in a few lines instead of a whole conversation.

[How Chord saves tokens](docs/tokens.md)

## A team that checks its own work

Give a task to a team: one agent plans, one builds, others review. You choose what needs approval, and the work isn't handed over until it has it. If they can't agree, you decide.

![A plan is sent back, improved and approved. Another agent builds it, and the change is approved before it is handed over.](docs/a-team-with-gates.gif)

## Agents that hand out work

Any agent can start others, in other projects and on other harnesses, and gather what they find. Each one has its own row, so you can look in or take over.

![A Claude session starts two more, one on Codex. They report back and the first sums up.](docs/agents-start-agents.gif)

## Start here, finish there

Move a session to another computer and it carries on, with the conversation and the changes you haven't committed.

![A session with uncommitted changes moves from a laptop to a desktop and carries on.](docs/move-to-another-computer.gif)

## Make it yours by asking

Describe the look you want and the agent makes it. Nothing changes until you allow it.

![Asked for something warmer, the agent proposes a theme. Once it is allowed, the whole app changes colour.](docs/ask-for-a-new-look.gif)

## Easy to miss

- **[Jump to what needs you](docs/focus-model.md):** <kbd>Cmd</kbd><kbd>.</kbd> opens the next session waiting for an answer.
- **[Rewind](docs/sessions.md#trying-another-approach):** go back to an earlier message and try again from there.
- **[Fork](docs/sessions.md#trying-another-approach):** try another idea in a copy of the conversation.
- **[Goals](docs/reference/sessions.md#goals):** type `/goal` and the agent keeps going until it gets there.
- **[Secrets](docs/reference/sessions.md#secrets):** let an agent use a token without the value showing up in the conversation.
- **[Quick chats](docs/sessions.md#chats):** ask something on the side without leaving what you're doing.
- **[Plugins](docs/plugins.md):** keep your to-dos, Git changes or pull requests beside your sessions.

## Before you start

You need at least one of `claude`, `codex` or `agy` installed. Chord finds the ones you have and helps you install the rest. To use your phone, [pair it with your computer](docs/phone.md).

## Learn more

**Start here:** [sessions](docs/sessions.md) · [window and panes](docs/layout.md) · [shortcuts](docs/focus-model.md) · [settings](docs/settings.md)

**Do more:** [phone](docs/phone.md) · [other machines](docs/remote.md) · [teams](docs/teams.md) · [handing out work](docs/orchestrator.md) · [browser](docs/browser.md) · [editor](docs/editor.md) · [plugins](docs/plugins.md) · [other harnesses](docs/manifests.md)

**Help build it:** [run it from source](docs/building.md) · [architecture](docs/architecture.md) · [testing](docs/testing.md) · [releases](docs/release.md)

Formerly Agent Workbench. [Your settings move over](docs/release.md#the-casks-and-formulas-under-the-apps-earlier-name).
