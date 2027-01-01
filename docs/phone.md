# The phone app

Chord's Android preview is available with the desktop's beta releases. It
needs Android 11 or later on an arm64 phone. [Pair it with a beta desktop](reference/phone.md#install)
signed in to a Chord account, then [start a session](reference/phone.md#start-a-session)
in a project on a computer or server, follow sessions, send
messages and answer what an agent asks. Before pairing, [try the demo](reference/phone.md#try-the-demo)
to explore six sample sessions offline.

In **New session**, tap **Project** to [make a folder or clone a
repository](reference/phone.md#making-projects-from-a-phone). Send the
first message while the clone runs. The computer starts the session
when the clone finishes. **Open a folder** finds one that is
[already on the computer](reference/phone.md#opening-an-existing-folder)
and makes it a project when the session starts.

Every paired phone can [answer a team approval](reference/phone.md#team-approvals)
that has used up its rounds. Tap **Reviewer waits for you** above the
message box to read what was asked for, then allow another round or waive
the approval with a reason. Tap the conversation's title to see the
whole run. Answers need a connection to the computer.

[The phone reference](reference/phone.md) covers installation, updates and
the preview's capabilities. [Privacy](reference/phone.md#privacy) explains
what access a paired phone has. On the same local network,
Android can [connect directly to a Mac](reference/phone.md#direct-connection)
while a conversation is open. [Building](building.md#the-phone-app)
covers running the app from source.

Use [View](reference/phone.md#folding-projects) to group requests above
the projects or order the list by name. Tap a project to fold it. Its dot shows the most urgent activity and the
number tells how many sessions need you. The phone remembers these folds.
A server that cannot tell which conversation was last [keeps the session
in the list](reference/sessions.md#after-a-restart) and says why it is waiting.
Chats stay on the computer. Projects inside Chord’s own folder are
unavailable for starting sessions from the phone.

Older main sessions fold into **Earlier** under each project. Open a
starter's count to see current children, then **Done** for finished
ones. Search finds sessions inside every fold. The
[sessions list reference](reference/phone.md#sessions-started-by-sessions)
explains attention requests, filters and nested folds.

Open the [composer controls](reference/phone.md#composer-controls) with
the ellipsis to change model or effort, search commands and skills, or
compact a conversation.

A conversation opens on its last turns and reads earlier messages as you
scroll up. When a session goes on from its notes, keep scrolling to
read the conversation before it. Tap **Briefing** under the message
that carried the notes to read them. The phone keeps read text and recently viewed pictures sealed
and available offline. Tap a thumbnail to open an image and pinch to zoom.
Cards appear even when the phone has yet to read the turn that presented the files.
Tap a presentation card or choose **Media** in the conversation’s menu to
see [images, documents, diagrams and HTML pages](reference/phone.md#presented-files)
the agent showed. The viewer shows a preview when available while an image
loads. Pinch a wide page to zoom in. Recently opened files are
available offline while the phone keeps their saved copies.
Unlocking returns to the file you were reading.
Drafts and waiting messages keep their attachments across restarts.
Where the account service offers it, words and images you send are also left sealed in
your account, so a computer that is asleep gets them when it is back,
[within 3 days](reference/phone.md#how-long-a-message-waits). On
Android they get there
[also with the app closed](reference/phone.md#with-the-app-closed-on-android).
A line under the message says
[how far it has come](reference/phone.md#messages-left-in-the-account),
and you can take it back until the agent has read it. The service can't read
the words or see the images, but it
[sees which phone wrote to which computer and when](reference/phone.md#privacy).
A message the agent reads late says when it was written, and the agent is
told so too. A failed message stays at its writing time. You can try it again or
[remove it with a short Undo](reference/phone.md#outgoing-messages).
The [image reference](reference/phone.md#images-in-earlier-messages)
covers availability and storage limits.
The list and conversation stay quiet through short interruptions. The
[connection reference](reference/phone.md#connection-recovery) describes
the 12 seconds allowed for reconnection. The [conversation reference](reference/phone.md#catching-up-an-open-conversation)
explains recovery, storage bounds and older desktops. The last listed
sessions stay in the list while the computer is away. The
[last listed sessions reference](reference/phone.md#last-listed-sessions)
explains how that list is restored and cleared.

An unlocked, paired phone can [run a command offered by the agent](reference/phone.md#commands-offered-by-the-agent)
as you on a connected computer. The mark beside the command opens a sheet
with the whole command, the computer and the folder, and only **Run** there
starts it. A reply lost on the way is asked for and the command is never
sent twice. This includes sessions where the agent is limited to reading. A waiting command runs only after the account
confirms the phone still has access. See [what pairing allows](reference/phone.md#privacy).

## Account settings

Settings shows the account, its computers and this phone's registration.
Rename the phone there or sign out without stopping sessions on the
computers. The account's look, colours and colour backgrounds follow the
desktop. On Android, text size follows the font
size setting.

The [account settings reference](reference/phone.md#account-settings)
explains device names, appearance and signing out.

When the account service offers notifications, open Settings › This phone
› Notifications to choose which sessions can reach this phone. Questions
include those the agent leaves at the end of a conversation turn. Open
one and type your reply. The session stays under **Needs you** until you
write, stop it or close it. A request alert opens the session that asked, even inside a closed fold. When an
agent shows files and asks about them, the alert opens the files with
the question underneath. A finished turn can open the same files with
the agent’s closing words and a reply field. The
[phone notification settings](reference/phone.md#phone-notifications)
cover permissions, delivery and privacy on Android and iPhone.

[Host notifications](reference/phone.md#host-notifications) explains
which waits the machine records and what it shares with the account.
