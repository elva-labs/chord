# Tokens

Chord is built to spend few tokens, whether you pay for each one or have a plan with limits. What this page describes is on from the start.

## Coming back to long work

An agent's provider keeps a conversation ready for a while, between five minutes and an hour. After that, the next message makes the model read the whole conversation again, which can cost far more than the message itself.

Agents in Chord keep notes as they work: what is being built, what was decided and what is still open. When you come back after that time to a conversation of 100,000 tokens or more, it [carries on from those notes](reference/sessions.md#going-on-from-the-notes) and its latest messages instead of all of it. The session keeps its row and name, and the original conversation is still there.

- Right-click a session and choose **Show notes** to read them.
- Choose **Resume whole** in the same menu, before sending a message, to go on with the full conversation.
- Turn off [Keep notes](reference/settings.md#keep-notes) in **Settings** › **Sessions** to always resume in full.

## Agents that start others

When one agent [starts another](orchestrator.md), Chord keeps the cost down:

- **The right harness:** an agent can start work on Claude Code, Codex or Antigravity CLI and name the model, so a simple job doesn't use the model that planned it, and the work can be spread over the plans you have.
- **A smaller model:** an agent on Opus starts Claude Code helpers on Sonnet, and one on Fable starts them on Opus. Reviews and helpers given a model of their own are left as they are.
- **Short reports:** each session ends with a short report, so the one that started it doesn't read the whole conversation.
- **Fewer interruptions:** reports that arrive close together are delivered together, so the first agent is woken once.

## Tools that wait until they are needed

Every tool an agent knows about takes up room in its context. Chord starts Claude Code with tool search on, so a tool is loaded when the agent needs it, and keeps its own instructions to the agents short.

## Set your own limits

A conversation that grows past a limit can be shortened, which Claude Code calls compacting. In **Settings** › **Sessions**, **Compact my sessions at** sets the limit for sessions you start. Leave it empty to use Claude Code's own. **Compact started sessions at** is for sessions an agent starts, and is 300,000 tokens unless you change it.

[Token reference](reference/tokens.md) has the exact rules and limits.
