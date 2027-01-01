# Sessions

[Open a project](reference/sessions.md#opening-and-creating-projects)
and click the plus beside its name. Press Enter to start, or choose
**Change** to pick a harness, login or [Codex profile](reference/sessions.md#codex-profiles).
Use **As** to pick an agent or team.

## Working in a conversation

Answer [questions and permissions](reference/sessions.md#permissions-and-questions)
above the composer. Click the [steps](reference/sessions.md#the-agents-steps)
to see what the agent is doing.

| To | In the composer |
| --- | --- |
| Find a command or skill | Type [`/`](reference/sessions.md#slash-commands-and-skills). |
| Share a file | Type [`@`](reference/sessions.md#mentioning-files) or [drop the file](reference/sessions.md#dropping-files). |
| Run a command yourself | Start with [`!`](reference/sessions.md#running-a-command). |
| Review code with Codex | Type [`/review`](reference/sessions.md#reviewing-code-with-codex). |
| Set a goal after the conversation starts | Type [`/goal`](reference/sessions.md#goals) and the objective, then choose **Set goal**. |

Open the [goal line](reference/sessions.md#the-goal-line) to edit or pause a goal.
Use `/goal clear` to remove it.

![A goal is set, the agent works until the tests pass, and the goal is marked as met.](goal.gif)

Enter a requested [secret](reference/sessions.md#secrets) in the masked
field on the session card. The agent can run commands that use it.
A lock marks the session. Open **Secrets** in the row menu to manage access.

![An agent asks for a token by name, and it is typed into a masked field.](secret.gif)

## Finding and resuming work

Press Cmd+P to find a session or Cmd+. to jump to the next one that
needs you. Use Ctrl on Windows and Linux. A [ringed dot](reference/sessions.md#what-a-row-says)
means the agent needs an answer or permission.

![A shortcut goes straight to the session that is waiting for permission.](next-waiting.gif)

- Click **×** to put a session away. It can keep working.
- Right-click the row and choose **Stop session** to end the run.
- Open **Earlier** under the project to [resume a session](reference/sessions.md#past-sessions).
  By default, projects move to **Inactive** after a quiet week.
- Open **Done** under a session to see work it started.

After a long break, Chord may [continue from notes](reference/sessions.md#going-on-from-the-notes).
To return to the original conversation, choose **Resume whole** in the
row menu before sending another message.

## Trying another approach

To [go back to an earlier message](reference/sessions.md#going-back-to-a-message)
in Claude Code or Codex, press Esc twice in the empty composer and pick it.

![An earlier message is picked, and the conversation goes on from there.](rewind.gif)

Wait for the turn to finish, then choose [Fork](reference/sessions.md#forking-a-conversation)
in the row menu to keep the original conversation intact. Claude Code
and Codex also offer **Fork from here** before earlier messages.

![A fork tries another idea while the original conversation stays as it was.](fork.gif)

## Chats

Click the chat bubble to work outside a project. Before the first message,
use the account chip to [pick a login and harness](reference/sessions.md#starting-a-chat).
Press Cmd+Shift+C on macOS or Ctrl+Shift+M on Windows and Linux to
show or hide [chats](reference/sessions.md#finding-a-chat).

![A quick question is asked in the chat window, beside the work.](quick-chats.gif)

## Sessions on other machines

With [another computer connected](remote.md), pick it below search.
Select a session to [follow it where it runs](reference/sessions.md#opening-a-session-on-its-machine).

To move work, keep both desktops awake and connected. Right-click the
session and choose [Move here](reference/sessions.md#moving-a-session-here)
or [Move to](reference/sessions.md#moving-a-session-to-another-machine).
Check which files will stay behind and which login the session will use.
Antigravity CLI needs the same resolved folder path on both computers.

Choose **Take back** on the source computer to [cancel a pending move](reference/sessions.md#holding-a-session-for-a-move).
After arrival, **Undo** remains available until work continues.
