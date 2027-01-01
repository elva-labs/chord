# <img src="docs/app-icon.png" width="36" height="36" alt="" align="top"> Chord

**Run Claude Code, Codex and Antigravity CLI side by side, from your desktop and your phone.** Your agents work with your own login, settings and tools. Chord shows what they do, tells you when they need you, and lets them use the app too.

![Chord in three looks: every session in a list, a conversation, and a diff. A phone in front shows an agent asking to run a command.](docs/hero.png)

```
brew tap elva-labs/elva
brew install --cask chord@beta
```

[Downloads for macOS, Windows, Linux and Android](https://github.com/elva-labs/chord/releases)

## Agents that show you, not just tell you

Ask where something happens and the file opens at that line. Ask how it works and you get a diagram. An agent building a web page opens it beside you and clicks through it to check its own work.

![An agent opens a file at the lines it means, draws a diagram, then tries the page it built in the browser.](docs/agent-uses-the-app.gif)

## Leave your desk, not your work

Your phone shows the same sessions as your computer. Answer a question, allow a command or start something new from wherever you are.

![A session on the desktop asks to run a command, a tap on the phone allows it, and the work goes on.](docs/answer-from-the-phone.gif)

## Every machine you have, private to you

Work on your laptop, your desktop or a server with no screen, all from one window. Run `chord-remote` on the server, sign it in, and its projects sit beside your local ones.

You own your data. What passes between your machines is end-to-end encrypted, and so is what your account keeps, so only you can read it. The account is optional, and you can export or delete everything in it whenever you like.

![A server signs in from its terminal and is approved in Chord. A session then runs on it from the desktop.](docs/your-server-in-chord.gif)

[Set up a server](docs/remote.md) · [What is encrypted](docs/reference/phone.md#privacy)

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
- **[Rewind](docs/integrated.md):** go back to an earlier message and try again from there.
- **[Fork](docs/sessions.md):** try another idea in a copy of the conversation.
- **[Goals](docs/sessions.md#goals):** type `/goal` and the agent keeps going until it gets there.
- **[Secrets](docs/sessions.md#secrets):** give an agent a token without it ever seeing the value.
- **[Quick chats](docs/sessions.md#chats):** ask something on the side without leaving what you're doing.
- **[Long work costs less](docs/tokens.md):** a big conversation you come back to goes on from its notes instead of being read again.

## Before you start

You need at least one of `claude`, `codex` or `agy` installed. Chord finds the ones you have and helps you install the rest. To use your phone, [pair it with your computer](docs/phone.md).

## Docs

Using it:

- [Sessions](docs/sessions.md): starting, reading a row, past sessions, in Chord or in a terminal.
- [Layout](docs/layout.md) and [settings](docs/settings.md): the window, and what each setting changes.
- [Hooks](docs/hooks.md), [browser](docs/browser.md) and [orchestrator](docs/orchestrator.md): what the agent can do in the app.
- [Tokens](docs/tokens.md): what Chord does to spare them on long work.
- [Focus](docs/focus-model.md): the shortcuts and who owns the keyboard.
- [Editor](docs/editor.md), [remote](docs/remote.md), [plugins](docs/plugins.md) and [platforms](docs/platforms.md).

Building it:

- [Building](docs/building.md): running it from source and verifying a change.
- [Architecture](docs/architecture.md): the one rule and the two halves.
- [Harnesses](docs/adapters.md) and [sessions in Chord](docs/integrated.md): how Claude Code, Codex and Antigravity CLI are driven, and [adding a harness by manifest](docs/manifests.md) for another, with [Grok Build](docs/grok.md) as one.
- [Testing](docs/testing.md), [CI and releases](docs/release.md), and the full behaviour of [sessions](docs/reference/sessions.md), [layout](docs/reference/layout.md) and [settings](docs/reference/settings.md).
