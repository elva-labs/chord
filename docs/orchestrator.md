# The orchestrator

Ask a session to divide a task among other sessions and report back.
The session that coordinates the work is the orchestrator. Start with
a concrete request, for example “Have one session check the import code
and another check the export code. Summarise what they find.”

The session needs [Chord’s tools](reference/hooks.md#the-agents-tools).
Open the projects you want it to work in first.

## Follow the sessions it starts

Expand the starting session in the session list. Select a child to read
its conversation. To see the work together, open **Sessions it started**
under the file tree. See [the session list and board](reference/orchestrator.md#in-the-panes).

When Chord [asks about a start](reference/orchestrator.md#what-the-user-is-asked),
check the project and prompt. Choose **Allow once** for that request
or **Don't allow** to refuse it. To review every start, set **Ask before
a session starts another** to **Every time** in **Settings** › **Sessions**.

## Choose how to delegate

- Ask for help directly for a single task.
- Choose a [team](teams.md) for recurring roles and approvals.
- To use a [workflow](reference/orchestrator.md#following-a-workflow),
  turn off **Agents and teams** in **Settings** › **Sessions**.
  Choose the workflow in the composer before the first message.

The [orchestrator reference](reference/orchestrator.md) covers worktrees,
communication between sessions and what happens when work ends.
