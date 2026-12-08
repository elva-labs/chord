# Claude Code goal fixtures

Real `/goal` sessions captured from Claude Code, so Chord's tests for the goal feature need no network. Each scenario has two files per version: `<version>-<scenario>.stdout.jsonl` holds every line Claude Code wrote to stdout, one JSON value a line, and `<version>-<scenario>.transcript.jsonl` is the session's transcript copied from `~/.claude/projects/<mangled cwd>/<session_id>.jsonl` after the process exited. The goal's own records (`goal_status` attachments, `local_command` system records, `stop_hook_summary`) are only in the transcript. On stdout a goal shows up as the `<synthetic>` assistant line (`Goal set: ...`, `Goal cleared: ...`, `No goal set`), as the synthetic user lines `Stop hook feedback:` and as the `result` lines.

## Versions and date

Captured on 2026-12-08 with `2.1.336 (Claude Code)` (`/tmp/claude-2136/node_modules/.bin/claude --version`) and `2.1.337 (Claude Code)` (`claude --version` on PATH). Both ran against the same signed-in account and the model `claude-haiku-5-5`.

## Invocation

Every run used a fresh scratch project (`git init`) and the user's normal signed-in configuration, except `hooks-off`:

    claude --model haiku --permission-mode bypassPermissions -p --verbose --input-format stream-json --output-format stream-json

Messages went to stdin as `{"type":"user","message":{"role":"user","content":"..."},"parent_tool_use_id":null,"uuid":"<uuid4>"}` lines. Stdin stayed open until the last `result` line arrived (or, for `clear-midturn`, until the third), then was closed. A message was sent only after the previous one's `result`, except where noted. Runs were capped at 4 minutes.

Scenarios and the messages sent:

- `met`: `/goal The file done.txt exists containing the word done`, then `Create done.txt containing the word done.`
- `notmet-met`: `/goal The files a.txt, b.txt and c.txt all exist`, then `Create a.txt only, then stop and wait.`
- `failed`: `/goal The user has typed the word banana into this chat themselves`, then `Say hello and stop.`
- `failed-year1990`: the retry for `failed` with `/goal The year is 1990`, then `Say hello and stop.`
- `clear`: `/goal ship the feature`, `/goal clear`, `/goal clear`, `/goal`
- `clear-midturn`: `/goal The file x.txt exists`, then `Count slowly from 1 to 5 using five separate bash commands sleep 1 && echo N.`, then `/goal clear`, all three sent half a second apart without waiting
- `hooks-off`: project `.claude/settings.json` is `{"disableAllHooks": true}`, `CLAUDE_CONFIG_DIR` points at an empty scratch directory (no login), message `/goal ship`

## Sanitized

The home directory became `/home/user`, scratch paths became `/project`, and the user name `user`. Session ids, message and record uuids, `toolu_`, `msg_` and `req_` ids became made-up ones, the same wherever one recurs within a stdout and transcript pair (not across pairs). In the init line `apiKeySource` is `"redacted"`. In transcripts `accountUuid` and `organizationUuid` are `"redacted"`, the account email is gone, the `api-request-shape` and `api-request-blob` records (the full prompts sent to the model) are dropped, and the attachments that carried the user's own instructions, prompt, skill and agent lists, environment and similar context (`instructions`, `session_context`, `prompt_snapshot`, `skill_listing`, `agent_listing_delta`, `deferred_tools_delta`, `mcp_instructions_delta`, `remote_session_change`, `output_style_instructions`, `credential_org`, `environment`, `date`, `model`, `output_style`, `total_tokens_reminder`) are reduced to `{"type":"<type>","redacted":true}`. Everything else is as written, including `<synthetic>` model lines, `local_command` records, `goal_status` attachments, timestamps and usage. No stdout line carried `isReplay`.

## Observed

Both versions behaved the same unless said otherwise. `/goal <condition>` is not a purely local command: it writes a `goal_status` sentinel (`met:false, sentinel:true, condition`), a `local_command` record `Goal set: ...`, then starts a model turn on the condition at once. The first message's `result` arrives when that turn ends. `/goal clear`, a repeated clear and bare `/goal` are local (`num_turns` 0, no model).

- `met`: sentinel, the goal turn creates the file, then `goal_status` `met:true` with `iterations` 1 (2.1.336: `durationMs` 6846, `tokens` 496; 2.1.337: 11409 and 566). No not-met records, no feedback lines. The second message got a normal turn.
- `notmet-met`: Claude created all three files in its first turn despite the message, so there was no not-met record and no `Stop hook feedback:`. One `met:true` record (2.1.336: 1 iteration, 8687 ms, 703 tokens; 2.1.337: 1, 13143 ms, 741). The not-met path is covered by `clear` and `failed`.
- `failed`, `failed-year1990`: never `failed:true`. The Stop hook said not met 18 times (9 consecutive blocks per message, 18 `Stop hook feedback:` lines on stdout, 18 not-met `goal_status` records with a `reason`), and each of the two turns ended through the cap: a `system` `informational` and `notification` (`stop-hook-block-cap`) starting `A hook blocked the turn from ending 9 consecutive times` and ending `overriding and ending turn.` The goal stays set afterwards. Same on both versions.
- `clear`: the unsatisfiable `ship the feature` goal ran into the same 9-block cap (2.1.336: 9 not-met records, 2.1.337: 13 over a longer run). Then `Goal cleared: ship the feature` (a `goal_status` with `met:true, sentinel:true`), `No goal set`, and `No goal set. Usage: \`/goal <condition>\``.
- `clear-midturn`: the goal turn finished first and met the goal (`met:true`, 1 iteration; 2.1.336: 18588 ms, 1160 tokens; 2.1.337: 24456 ms, 1377), and the count message was folded into that same turn. The `/goal clear` answered after the turn ended, with `No goal set` because the met goal was already gone, and no cleared sentinel. So the capture shows the clear waiting for the running turn but not a clear that removes a live goal.
- `hooks-off`: no model work. The synthetic answer and result are `/goal can't run while hooks are restricted (disableAllHooks or allowManagedHooksOnly is set in settings or by policy).` with `num_turns` 0.

A `/goal` command is written to the transcript as a `user` entry whose content starts `<command-name>/goal</command-name>`, right after the `goal_status` sentinel of the setting it made, with the `uuid` of the stdin message that carried it, also for a command that waited behind a running turn. That `uuid` is the `command_uuid` of the command's `command_lifecycle` lines on stdout, which the sanitizing kept in step, so the pairing shows in every capture of both versions; the replay test holds each setting to it.

Differences between the versions: 2.1.337 transcripts add `api-request-route` records and a `deferred_tools_record` attachment, and more `rate_limit_event` lines on stdout. No goal behavior differs; counts of not-met rounds and durations vary run to run.

## What reads them

`src/claude_stream_goal_fixtures.rs` reads every scenario of both versions back through the stream a line at a time, writing the transcript as far as the agent had by each turn's end, and holds the stream to what each capture shows: the answers to each command with the message they answer, the checks not met, the end of a met goal with what it counted, the refusal, and what the transcript holds as a session starts. The end-to-end goal tests in `src/integrated_stand_in.rs` script the stand-in with the same lines. After upgrading Claude Code, capture the scenarios again on the new version as above, add its files and version to `VERSIONS` in that test, and keep the oldest supported version's files beside them.
