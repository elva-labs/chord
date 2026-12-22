# ACP fixtures

The ACP driver's contract tests (`src/acp_contract.rs`) read these files, so
they need no network.

`schema-v1.json` is the Agent Client Protocol's published v1 schema, the
`schema.json` asset of release `schema-v1.35.0` (2026-11-23, at commit
065b57951b6b2a91ac5eddd249e145d1f6d54545), unchanged:
https://github.com/agentclientprotocol/agent-client-protocol/releases/download/schema-v1.35.0/schema.json
(sha256 d3ddaefbee593abf74beeda91bdf57b58ef99bf90219dc1cb4ae90be3ba18518),
fetched 2026-12-01. It is the work of the Agent Client Protocol's authors under
the Apache License 2.0, whose text is in `LICENSE-ACP`; the project has no
NOTICE file. To take a newer schema, replace the file with a later release's
asset and update this paragraph.

`agy-1.5.20.jsonl` and `agy-1.5.24.jsonl` hold every message `agy acp` wrote
in two runs on the oldest supported release and the latest verified release,
covering new, resumed and loaded conversations, permissions, questions,
configuration changes, steering, cancellation, an error in words and closing,
one a line. An answer names the method it answers in `answers`. Left out: the
answer to `session/list`, which named the user's other folders, and to
`session/set_model`, which the driver never sends. The `_meta.antigravity.tier`
values are replaced with placeholders of the same shape, and the session ids
and tool call ids with made-up ones, each the same wherever it recurs.

`agy-extras.json` pins what `agy` takes and sends outside the schema: the
`_meta` it takes the instructions under, the `_meta` it answers with, and the
members it adds that the driver reads. None of these is in the published
schema, so nothing but these tests holds `agy` to them.

Nothing here says whether a newer `agy` still behaves as the capture does. After
upgrading `agy`, a maintainer runs the ignored `agy_upgrade_check` tests
against a signed-in `agy`; the testing doc says how, and what each checks. They
read `agy-1.5.24.jsonl` for the latest captured version. When a newer `agy`
passes and a new capture is taken, keep the oldest supported release's capture
beside it so the contract tests hold the driver to both ends of the supported
range; the oldest version Chord's conversations need, which the sessions doc
says, moves only when Chord begins depending on something older versions lack.

`opencode-1.19.6-derived.json` contains examples derived from the bundled
source of OpenCode 1.19.6. Each pairs a tool update with the parameters of
a permission request. The shell, edit and read tools supply the permission
metadata. The ACP adapter builds the request from that metadata and the
update from the tool input. The ids, paths, command and file contents are
illustrative. No live session was recorded.
