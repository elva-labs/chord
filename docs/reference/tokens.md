# Tokens

Check when a session [continues from notes](#going-on-from-notes),
how [tool search](#tool-search) affects context and what Chord records
in the [usage log](#usage-log). The [tokens guide](../tokens.md) covers
the controls for notes and compaction.

## Going on from notes

With [Keep notes](settings.md#keep-notes) on, Chord checks the size
and age of a conversation before continuing. For the usual case, the
context must reach 100,000 tokens and the prompt cache must be near
expiry. Chord allows two minutes for an hour-long cache and thirty
seconds for a five-minute cache. It assumes an hour for Codex and
Antigravity CLI.

A fresh conversation keeps the row, name and notes. The briefing includes
the brief, open items, notes, first message and recent exchanges. A slash
command goes alone. The briefing waits for the next ordinary message.

See [the continuation rules](sessions.md#going-on-from-the-notes) for
account changes, started sessions and the checks before a resume.

## Notes and the brief

A session can keep up to twelve open items. The agent can replace a
note or close an item as work progresses. The briefing includes every
open item. See [notes](sessions.md#notes) for what the agent can read
and what you can recover from earlier conversations.

## The tools say less

The instructions Chord gives an agent about its tools stay between roughly 2,600 and 3,600 characters, depending on the session, inside the 4,096 characters Claude Code keeps of a tool server's instructions, so they arrive whole. A test fails if one grows past that. Codex shows its model only the start of such instructions until it takes up a tool, so a Codex session is given them whole as developer instructions. Rules that belong to one tool live in that tool's description, which a session reads when it takes the tool up. Descriptions are written short.

The size of both is recorded: the bytes of the instructions and of the tool list as it is sent, for each kind of session, with default settings and no plugin running. A test fails when either differs from the record, smaller as well as larger, and prints the measured values and the command that records them. A change in size is therefore a line to review in the change that causes it.

The `sessions` listing for an orchestrating session gives open sessions in full and a session that is over as one short line, the last ten only. `all` lists the rest and `find` matches words of a name.

## Tool search

By default, Chord starts Claude Code with `ENABLE_TOOL_SEARCH=true`: yours and those another session started, in a terminal or in Chord. Unless Claude Code turns tool search off itself, as it does where `CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS` is set, the ToolSearch tool is disallowed or the endpoint refuses its beta, the tools of its servers, Chord's among them, stay out of its context until the model loads one by name with Claude Code's own tool search, which tells the model how. A current Claude Code searches tools without the variable too, except in a conversation that has already run without tool search, which it keeps that way until it is compacted or cleared; the variable turns it on there as well. Chord leaves the variable out where you set it yourself, in your environment or in the `env` of a Claude Code settings file, for a Claude 3 model, which has no tool search, and on Vertex (`CLAUDE_CODE_USE_VERTEX`) for a model before Claude 4.5, which has none there. Codex is given nothing.

## Orchestration

A session started by another session:

- runs one model below its starter's when nothing names a model, the starter is a Claude Code conversation above Sonnet, and the step is not a review. Opus runs under Fable and Sonnet under Opus. The start's answer says the model. Taken up again, by a line, a start naming it, a restart or you, it runs on the model it ran on, unless what takes it up names another.
- compacts at 300,000 tokens of context, unless you set another figure for started sessions under Claude Code context in the [settings](settings.md#sessions), or none, which leaves it to Claude Code. A Claude Code conversation in Chord goes on from its notes at that figure instead of compacting, before the next message sent to it, as [going on from the notes](sessions.md#going-on-from-the-notes) describes; a turn that runs on past it is told to bring its notes up to date and end, and Claude Code still compacts one that does not stop. Claude Code sessions you start yourself compact where Claude Code says unless you set a figure of their own. Your own setting or variable wins: where `CLAUDE_CODE_AUTO_COMPACT_WINDOW` is in your environment or the `env` of a Claude Code settings file, or `autoCompactWindow` is set in one, Chord passes no figure.
- keeps its own Claude Code conversation's prompt cache for five minutes, through `CLAUDE_CODE_PROMPT_CACHE_TTL=5m`, when it is resumed too. Its subagents keep Claude Code's default, which reads `CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL` instead. Writing a cache for five minutes costs less than writing one for an hour, and a started session's turns seldom wait long on each other. Sessions you start yourself keep the harness's default, which is an hour on a subscription. On an API key, Bedrock or Vertex the default is already five minutes, so the variable changes nothing there. Chord leaves the variable out where you set a lifetime yourself: the variable or `ENABLE_PROMPT_CACHING_1H` in your environment or in the `env` of a Claude Code settings file, or `promptCacheTtl` in one. Chord reads the settings files on disk, not a policy set through a macOS profile, the Windows registry or Claude Code's remote managed settings. Going on from notes judges each conversation by the lifetime its last request actually used, so a started session is cold five minutes after it, and one that starts sessions of its own has its reports gathered as a cold starter's after four minutes of rest.
- is put away once its work is over and five minutes have passed with nothing open on it, so finished rows do not pile up. A line from its starter brings it back where it ran.
- is reported to its starter together with others. While the starter's cache is warm, reports are held about half a minute and at most two minutes. Once it is cold, a wake waits until none of its sessions is working, or twenty minutes. A wait or a message from you is never held.

Each started session is asked to end with a short report that someone without its context could go on from, so the starter reads that and does not ask for more.

## Usage log

Chord keeps a log of tokens per turn, context sizes and resumes, wakes and starts for each session, in its folder in your home directory. Chord uses the log to tune the limits above and to match presentations to sessions. Only conversation ids and session tokens are read back for that match.
