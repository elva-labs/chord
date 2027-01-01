# Layout

The window has three panes: projects and sessions on the left, the agent in the middle, and the changes on the right. Below them sits a panel for plain shells, and along the foot a status bar. The [layout reference](reference/layout.md) describes all of it in full.

## The three shapes

- **Working**: the three panes. The agent takes whatever room the side panes leave. With no project open the changes pane stays away, and the agent pane says `Open a project to start.` over Open project. With a project and no session on screen, it offers New session.
- **Reviewing**: the changes pane grows into a file viewer and the sessions pane folds. Open a file or press <kbd>Cmd</kbd><kbd>D</kbd> to enter it, and <kbd>Esc</kbd> to leave. In a narrow window the viewer takes the agent's place. Hiding the changes pane brings the agent back.
- **Editing**: the file tree and an editor take the middle, and the agent moves to the right pane, still running. Switch with Agent and Editor in the top right corner, or <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>E</kbd>.

## Showing and hiding panes

| Keys | Does |
| --- | --- |
| <kbd>Cmd</kbd><kbd>B</kbd> | Fold or open the sessions pane |
| <kbd>Cmd</kbd><kbd>\\</kbd> | Hide or show the right pane |
| <kbd>Cmd</kbd><kbd>J</kbd> | Hide or show the terminal panel |
| <kbd>Cmd</kbd><kbd>1</kbd> to <kbd>4</kbd> | Focus sessions, agent, changes or terminal |
| <kbd>Cmd</kbd><kbd>5</kbd> | Focus the status bar |

A folded sessions pane keeps a narrow column with each project's session dots, or one dot for a [collapsed project](reference/sessions.md#collapsing-a-project). When the window gets too narrow for three panes, the changes pane goes first, and the sessions pane folds only when it cannot keep 240 pixels beside the agent. They come back when there is room. See [what gives way](reference/layout.md#what-gives-way-in-order).

## Dividers

Drag the gap between two panes to resize them. Double-click it to go back to the default width. A pane keeps the size you chose: a narrow window draws it smaller for the moment, and it widens back once there is room. With the divider focused, the arrow keys move it, by more with <kbd>Shift</kbd>. See [dividers](reference/layout.md#dividers).

## Compact mode

**Compact window** under **Appearance** takes the sessions pane out of the layout. It slides in over the other panes when the pointer reaches the window's left edge, or with <kbd>Cmd</kbd><kbd>1</kbd> or <kbd>Cmd</kbd><kbd>B</kbd>. See [compact mode](reference/layout.md#compact-mode).

## The status bar

The row along the window's foot names, for a session on another machine, that machine first, then the branch the session on screen works on and, with more than one account, the account and how much of its allowance is used. While the sessions pane is out of sight, it says at its right end how many sessions wait for you. The session's state is on its row's dot, and its model on the composer; a terminal session, which has no composer, says it on the agent pane's header. See [the status bar](reference/layout.md#the-status-bar).

## The terminal panel

Use Cmd+J to show or hide the panel. Open a shell with Cmd+T on macOS
or Ctrl+Shift+T on Windows and Linux. With the panel focused, Cmd+W
(Ctrl+W) closes the current shell. Shells follow the session where you
opened them. See [the terminal panel](reference/layout.md#the-terminal-panel)
for splitting a shell and switching between shells.

## The field above the tree

The field at the top of the changes pane narrows the tree to matching paths. <kbd>Cmd</kbd><kbd>F</kbd> filters files, and <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>F</kbd> searches inside them. A folder you open or close yourself stays that way, through restarts too, and keeps what was open inside it when closed. A folder with a great many changes beneath it, such as thousands of new files, waits to be opened, and Collapse all folders in the command palette closes them all. See [the field above the tree](reference/layout.md#the-field-above-the-tree).

## Under the tree

Folds at the foot of the tree's column hold what the agent has presented (Media), the sessions the one on screen has started, the processes running under the project, the session's browser tabs, and sections that plugins add. See [under the tree](reference/layout.md#under-the-tree).

## The viewer

The viewer shows a file's diff or its source, and renders Markdown, HTML, Mermaid and SVG, images and PDFs. The switch in its bar, or <kbd>Cmd</kbd><kbd>E</kbd>, goes between the views. Right-click an image file to copy it or its path. A file an agent's answer names [opens here](reference/sessions.md#files-an-answer-names) with a click on its name. See [inside the viewer](reference/layout.md#inside-the-viewer).

## Editor mode

In editor mode the tree keeps a column on the left and the editor takes the rest, with the agent on the right. [Editor](editor.md) says what the editor does, and [editor mode](reference/layout.md#editor-mode) how the panes are sized.

## Zoom

<kbd>Cmd</kbd><kbd>=</kbd> and <kbd>Cmd</kbd><kbd>-</kbd> make the text larger or smaller, in the terminal or the editor that has focus and otherwise in the session on screen, and <kbd>Cmd</kbd><kbd>0</kbd> puts it back. See [zoom](reference/layout.md#zoom).

On Windows and Linux, read <kbd>Ctrl</kbd> for <kbd>Cmd</kbd> unless a different shortcut is given. See the [full shortcut table](focus-model.md).
