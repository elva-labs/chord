# Hooks

Let a session show you files, respond to a selection or start another
session. Hooks tell Chord when the agent works, finishes a turn or
needs an answer.

## Check that hooks are on

Open **Settings** › **Sessions** and check **Let sessions talk to Chord**.
It starts on for a new installation. Expand **By project** to make an
exception. Chord applies the choice when it opens the project.

Enabling hooks writes to the project’s harness configuration.
See [what Chord installs](reference/hooks.md#what-is-installed) and
[what it removes](reference/hooks.md#removing-them).

## Try the tools

- Ask “Show me where the timeout is set.” The agent can open the file
  at the relevant lines.
- Select lines in the viewer and ask “What does this do?”
- Ask for a diagram of a request. Open **Media** below the file tree
  to find it again.
- Ask the session to [delegate a task](orchestrator.md).

See [the agent’s tools](reference/hooks.md#the-agents-tools) for examples
and [live updates](reference/sessions.md#live-updates) for how the
session list and changes pane stay current.
