# Grok Build as an added harness

Besides its built-in harnesses, Chord runs a harness described by a
manifest: a TOML file that says in plain data what the harness is called,
the program that runs it and the arguments it takes. The manifest below
adds Grok Build, xAI's coding agent and CLI. [Adding a harness by
manifest](manifests.md) says what each of its keys does.

## Adding it

1. Install Grok Build and sign in to it.
2. Save the manifest below as `grok.toml` in `~/.chord/harnesses/`.
3. Open Settings, and turn Grok on under Added harnesses in the Setup tab.
4. Restart Chord, which offers Grok from then on.

A manifest names a program Chord runs with your rights, so it stays off
until you turn it on. A file that changes afterwards is off again until you
turn it on again; see [turning it on](manifests.md#turning-it-on).

## What to know first

- The community grok-cli also installs a program called `grok`, and Chord
  cannot tell the two apart. Where it is installed, Chord takes it for Grok
  Build, and it would take the command that starts a conversation as its
  first message. Leave this manifest off on a machine that has it.
- Grok's turns in a terminal are not heard: Chord does not see when a
  terminal session works, waits or asks. Grok runs a project's hooks only
  once the folder is trusted. Its conversations in Chord are heard.
- Its conversations cannot go back to before a message, and cannot be
  forked in Chord.

## The manifest

```toml
# Grok Build, xAI's coding agent and CLI, as a harness Chord runs.
#
# Put this file in the harnesses folder under Chord's own folder, then turn
# it on under Added harnesses in the Setup tab of Settings. Its
# conversations in Chord are heard; its turns in a terminal are not, since
# Grok runs a project's hooks only once the folder is trusted.
#
# The community grok-cli also installs a program called `grok`, and Chord
# cannot tell the two apart: it would be taken for Grok Build, and would
# take a conversation's `agent stdio` as its first message. Do not turn
# this manifest on where that one is installed.

id = "grok"
product = "Grok Build"
name = "Grok"
binary = "grok"
version = ["--version"]
dir_var = "GROK_HOME"
default_dir = ".grok"
# On Windows, xAI's line is
# `irm https://x.ai/cli/unified/install.ps1 | iex`.
install = "curl -fsSL https://x.ai/cli/unified/install.sh | bash"
docs = "https://docs.grok.com/build/overview"
# Grok also takes `xhigh` and `max`, and drops an effort it does not know.
efforts = ["low", "medium", "high"]

[sign_in]
terminal = ["login"]
page = "an xAI sign-in page"

[terminal]
new = []
resume = ["-r", "{session}"]
effort = ["--effort", "{effort}"]
mode = ["--permission-mode", "{mode}"]
# The `--` keeps a prompt that names a subcommand, such as `login`, from
# running it.
prompt = ["--", "{prompt}"]

[conversation]
protocol = "acp"
# The mode comes before `agent`, as one of Grok's own options, and holds a
# conversation in Default whatever the user's Grok settings say.
args = ["--permission-mode", "default", "agent", "stdio"]
# Grok's ACP agent offers no modes, so a conversation stays in Default.
modes = false
busy = "interrupts"
compact = "/compact"
# Grok also runs Claude Code's hooks: a project's, which hold Chord's own
# for Claude Code, and the user's in ~/.claude. A conversation runs none of
# them.
env = { GROK_CLAUDE_HOOKS_ENABLED = "false" }

# Grok's terminal honours only these modes; it runs any other as Default.

[[modes]]
id = "default"
label = "Default"
standing = 1
asks_first = true

[[modes]]
id = "auto"
label = "Auto"
standing = 4

[[modes]]
id = "bypassPermissions"
label = "Bypass permissions"
standing = 5
startable = false

[records]
from = "acp"

[limits]
from = "none"
```
