# Tokens

Keep a long task going after a break without asking the model to read
the whole conversation again. Leave **Keep notes** on in **Settings** ›
**Sessions**. Right-click a session and choose **Show notes** to read
its brief, decisions and open items.

## Going on from notes

When a large conversation’s prompt cache has expired, Chord can start
a fresh conversation with a briefing. It stays in the same row. Scroll
up to read earlier messages.

To return to the original conversation, choose **Resume whole** in the
row menu before sending another message. To always resume the full
conversation, turn off [Keep notes](reference/settings.md#keep-notes).

The [continuation rules](reference/sessions.md#going-on-from-the-notes)
explain when Chord uses a briefing and what it includes.

## Claude Code context

In **Settings** › **Sessions**, use **Compact my sessions at** for
sessions you start and **Compact started sessions at** for sessions
another agent starts. Leave the first field empty to use Claude Code’s
default. The second defaults to 300,000 tokens.

See [session settings](reference/settings.md#sessions) for the limits and
[the token reference](reference/tokens.md) for prompt caching, tool search
and usage logging.
