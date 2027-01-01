# Layout

Pick a session on the left, talk to the agent in the middle and
review its changes on the right. Open the terminal panel below the panes
to run shell commands. On Windows and Linux, use Ctrl in place of Cmd
unless a shortcut specifies otherwise.

## The three shapes

- **Working** keeps the agent beside the list of changed files.
- **Reviewing** opens a file in the viewer. Press Cmd+D to toggle the viewer.
- **Editing** puts the editor in the middle and the agent on the right.
  Switch with Cmd+Shift+E.

See [how the panes fit](reference/layout.md#the-three-shapes) in each mode.

## Showing and hiding panes

| Keys | Does |
| --- | --- |
| <kbd>Cmd</kbd><kbd>B</kbd> | Fold or open the sessions pane |
| <kbd>Cmd</kbd><kbd>\\</kbd> | Hide or show the right pane |
| <kbd>Cmd</kbd><kbd>J</kbd> | Hide or show the terminal panel |
| <kbd>Cmd</kbd><kbd>1</kbd> to <kbd>4</kbd> | Focus sessions, agent, changes or terminal |
| <kbd>Cmd</kbd><kbd>5</kbd> | Focus the status bar |

When space runs out, Chord hides changes first, then folds sessions.
Widen the window to [bring the panes back](reference/layout.md#what-gives-way-in-order).

## Dividers

Drag a gap to resize a pane. Double-click to restore its default size.
You can also [resize with the keyboard](reference/layout.md#dividers).

## Compact mode

**Compact window** under **Appearance** takes the sessions pane out of the layout. It slides in over the other panes when the pointer reaches the window's left edge, or with <kbd>Cmd</kbd><kbd>1</kbd> or <kbd>Cmd</kbd><kbd>B</kbd>. See [compact mode](reference/layout.md#compact-mode).

## The status bar

Check the [status bar](reference/layout.md#the-status-bar) for the branch,
remote machine and account usage. When the session list is hidden,
the bar shows how many sessions need you.

## The terminal panel

Use Cmd+J to show or hide the panel. Open a shell with Cmd+T on macOS
or Ctrl+Shift+T on Windows and Linux. With the panel focused, Cmd+W
(Ctrl+W) closes the current shell. Shells follow the session where you
opened them. See [the terminal panel](reference/layout.md#the-terminal-panel)
for splitting a shell and switching between shells.

## The field above the tree

Press Cmd+F to filter paths or Cmd+Shift+F to search file contents.
Choose **Collapse all folders** in the command palette to close the
whole tree. See [searching the tree](reference/layout.md#the-field-above-the-tree).

## Under the tree

Expand [the sections below the tree](reference/layout.md#under-the-tree)
to find **Media**, sessions the agent started, running processes, browser
tabs and plugin actions.

## The viewer

Click a file in the tree or a [file name in an answer](reference/sessions.md#files-an-answer-names).
Press Cmd+E to switch between available views. Right-click an image
file to copy it or its path. See [viewer controls](reference/layout.md#inside-the-viewer).

## Editor mode

Choose **Editor** to [edit files](reference/editor.md) while the agent keeps
working. Choose **Agent** to return to the conversation.

## Zoom

Press Cmd+= or Cmd+- to change text size and Cmd+0 to reset it.
[Zoom](reference/layout.md#zoom) applies to the focused terminal or editor,
or to the conversation when neither has focus.
