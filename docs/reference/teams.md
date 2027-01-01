# Teams

Use the [team flow](#in-the-window) to see who is responsible for a
change and [which approvals apply](#what-a-team-holds). To start with
an existing team, follow the [teams guide](../teams.md).

## Setting up a team

In **Settings** › **Agents**, choose **New team**. With no teams, choose
a starter or **Blank team**. Pick who leads,
plans and builds. Under **Plan** add **Approval of the plan** to require
a review before building. Under **Build** use **Approval of the change**
to check the result. To limit an approval to particular files, open its
menu and set **Only when it touches**, for example to `infra/**`.

Set **Review rounds** to control when a reviewer who keeps requesting
changes must wait for you. Add any other agents under **Can also call**.
Choose **Save**, then pick the team from **Agent or team** in a new
conversation. The same menu offers **New agent…** before the first
message. See [team settings](settings.md#teams) for the full flow.

## How the lead divides work

A team names who leads, who plans, who builds, the other agents the lead
may call and the approvals their work needs. The lead is the session the user
starts with the team. A team may name an agent and starting models for the
lead; otherwise the lead starts as a plain session on the model chosen at
start, and the user may still change the lead's model at any point during
the run.
When a team names a builder, the lead only reads and gives the change to
the builder through a session of its own, as an orchestrator under a
workflow does (see [orchestrator](orchestrator.md)). When no builder is
named, the lead builds the change itself. When a member is named to plan,
the lead hands it the task and records the plan itself with the `plan`
tool. Whoever drafted the plan, the lead first checks it against what the
user asked for before the approvals. The lead handles small steps itself, such
as checking CI, asking a member a question or marking a pull request ready
and commenting on it. When its sandbox refuses a step, the lead asks the
user rather than starting a session.

The lead is told to prefer trusted read-only GitHub tools for issues and
repository details. Neither read needs a `git fetch`, which can update
local references. The lead runs reads separately from writes unless the
task needs both a fetch and a GitHub read, both need approval and the
policy allows one request for both.

In a Codex team run, even a separate
`gh issue view` or `gh repo view` can still ask for approval to use the
network. See [permissions](../integrated.md#permissions).

## What a team holds

A team has a name, optionally a lead (an agent by title and models in order
of choice), optionally a planner and a builder (each one of its members by
title; missing means the lead), its members and its approvals.

A member is an [agent](settings.md#agents) by its title, with the models it
may run on, any where it lists none. Three sessions of a member may run at
once; the team does not set it.

An approval names the member who gives it, its approver, and when. The settings file keeps approvals as `gates`, and the agents' tools call one a gate. It is given:

- **on the plan**, before building;
- **on the change**, before handing over.

An approval may name paths, as globs relative to the project such as `infra/**`,
and then holds only when the plan or the change touches one of them. In a
glob, `*` stands for any characters within one part of a path, `?` for one
character, and a part that is `**` for any number of parts. Its approver may ask
for changes as many times as the approval has rounds on the plan, and as many on the
change in each folder, and then it waits for the user there. A team sets its
approvals' rounds, from 1 to 10, and an approval may set its own in place of the
team's; where neither does, an approval has three. A run keeps the rounds its
approvals had when it began.

Chord ships three teams:

- **Solo with a review**: the lead plans and builds, and a Reviewer
  approves the change.
- **Ship with checks**: the lead plans, a Developer builds, a Researcher
  and a Tester may also be called, the Security reviewer approves the plan
  and the change, the Cloud architect approves a plan that touches
  `infra/**`, and a Reviewer approves the change.
- **Quick fix**: the lead plans, a Developer builds, and a Reviewer
  approves the change.

How the settings file keeps them, how they are made and changed on the
Agents tab, and how a file from before teams is given its own, is in
[settings](settings.md#teams). A team made from a
workflow keeps its agents and models, and its review limit as rounds, one
more than the limit so the user is asked after as many reviews as before.
It does not keep the orchestrator's model or how many sessions a step runs
at once.

## A team's run

A run begins when its lead starts, with the team as it was then and the
commit the lead's folder was at. A session already under way that takes a
team up begins its run there: from the commit its folder is at then, so
whatever is not committed counts as the run's change (see [In the
window](#in-the-window)). It records the sessions the lead starts as the
team's members, each with its agent, its brief and the folder it works in,
the plan the lead writes, the verdicts on its approvals, the approvals the lead
kept, the lead's hand-over, the user's waivers and the rounds the
user allowed. It is kept in a small database in Chord's directory in the
user's home, and nothing of it is written into the project.

Every later start of a lead that keeps its team goes on with the run it has,
under the team the run began with, its agents those the team has now. That
includes a resume, a fresh conversation from its notes and a start after the
window opens again. An ended run of the team the start names holds again
from then, without the waivers and allowed rounds it had. An ended run of
another team is one the lead left, and stays ended. A later start never
begins a run: where none is kept, or the team is no longer in use, the lead
starts leading none, says so in its conversation and stops naming the team.
While agents are switched off it leads none and says so on each start, and
keeps the team for when they are on. A start is refused while the settings
cannot be read. The lead starts only the team's agents in its run, and a
session it starts outside the team is refused.

Which agents those are follows the team as the settings have it now, with
the models the team gives each. An agent the user adds to the team while a
run goes can be started by that run at once, and one taken off the team is
not started anew. A refused start names the agents the team has now, the
`gates` tool lists them with their models, and a lead started again is told
them. Sessions already started go on, and can be resumed, whatever becomes
of their agent in the team. An agent whose description, model or effort
changes is started as it is then, and its running sessions keep what they
were started with. Who leads, plans and builds, and the approvals with their
rounds, stay as the run began.

The lead is told when the agents its run may start change: which were added
or removed, and which it can start now. The news never interrupts a turn. It
goes along with the user's next message, answers a wait the lead holds, or
wakes the lead once it is [idle](orchestrator.md#when-it-is-idle). An agent
added and taken off again before the lead has heard is no news, and a change
to an agent's models or text is not told. A lead that has handed its run
over is not woken for it, and hears it with whatever reaches it next. News
still waiting when the run ends is dropped.

An approval whose approver is taken off the team still holds: it takes the verdict
of a session of that agent already in the run, or the user waives it.

A run finds its team by name. Where the team is renamed or deleted the run
keeps the agents it last had, and later changes to the team's agents do not
reach it. A refused start and the `gates` tool then say that no team has the
name any more. The run keeps its agents too while the settings cannot be
read.

A member is named by the id of the conversation it is on, or by any id it
went by in the run, such as the one it had before it went on as a fresh
conversation or from the conversation before it. Each is given whole or by
its start, as a tool names any session (see
[orchestrator](orchestrator.md#the-tools)). The ids the members are on now
are matched first, and the ids they went by only where none of those fits.
A name that fits more than one member names none of them, and so does
every name while the run cannot be read. A session in the run resumes only
a session named as a member this way.

A member that only reads as it joins the run starts again and goes on
reading only while the run has not ended and agents are switched on, unless
reading only was switched off for its session. A lead that only reads,
since its team names who builds or its agent only reads, is held to that
for as long: the Reads only switch in its session is locked and names the
team.

A run ends when its lead's session is closed for good, or when the session
leaves its team for another team, an agent or no agent. It does not end
while the lead still runs or is being started, such as a session resumed
from History while its stopped row is still open, so leaving a team stops
the session, ends the run and starts the session again on its
conversation. The sessions the team started keep running, in no run.
A team taken up after another begins a run of its own, which takes over
none of the earlier run's plan, approvals or waivers, and nor does the
same team taken up again; the earlier run's record is removed then. An ended run is kept for
30 days and then removed.

The plan is kept in versions, each with a hash of its text and the paths it
names, the paths sorted, so the same paths in another order are the same
plan. The paths are the lead's own list, and nothing checks them against
the work: an approval on some paths is needed when the plan names one of them
or a folder one of them is in. A path the lead leaves out puts its approval off
until the change touches it, and by then the building it was meant
to come before is done.

Before a new lead can write, Chord lists the checkouts of its repository
and the other projects open on that machine. It records the tips of
local branches in each repository, including branches no checkout is on.
It records each checkout's branch, commit, index and working files.
It includes untracked files and leaves out ignored files. A checkout
that still matches all four contributes no change. Joining another
member or resuming the lead leaves the record alone. A session taking up
a team partway through a conversation makes no such record. The session
could already have written in any of those folders, including worktrees
used by a previous team.

Chord reads up to four checkouts at once and limits the time spent on
each and on the whole record. It keeps the starting commit even when
it cannot read the working files. This can happen with a nested repository,
a split or sparse index, or more than 64 MiB of files to add to the
in-memory index. Files left over in the checkout can then keep an approval open.
So can earlier edits to files marked `assume-unchanged` or `skip-worktree`,
and files a Git clean filter transforms. Chord runs no project filters
when recording the start.

The change is the work in each checkout the run's work is in, committed
or not, untracked files included: the lines it adds and removes in each
file from its base, as a hash, and the paths changed there. A file's lines
count without the lines around them. Each run of them is placed in the
file as the base has it: lines taken out by the line they were there,
lines put in by the line there they follow. The same lines taken out of,
or put in at, another place in the file are another change. Its path, its
mode, a rename, a deletion and the contents of a binary file count as
well. The lead's checkout counts from the commit the run began at, and a
member's own folder or worktree from the newest commit it shares with
that one. A folder in [another repository](#work-in-another-repository)
counts from a commit of its own. A folder nothing changed in is left out,
and so are the folders of members that only read, and a member's folder
that no longer exists, which `gates` names. Chord also leaves out a folder
whose work has all reached the remote's default branch, as far as Chord
knows it (see [the remote a run follows](#the-remote-a-run-follows)).
A clean checkout whose commit is in the default branch's history stays
merged even if that branch later undoes the work. This includes a run
whose starting commit reached the branch as a squash. Where the branch
contains the starting commit, a clean checkout with the same files as
the branch counts too.

For a clean folder Chord also looks for a squash after the newest
commit the folder shares with the default branch. One commit must have
changed every path in the folder's change. Applying the change to that
commit must leave its files untouched, and undoing it on the first parent
must leave the parent's files untouched. The commit can include other
work. Chord compares file contents and modes directly, ignoring Git merge
drivers and attributes. An added file must land with the same contents
and mode. A rename needs both the removal and the addition.
Binary files, symbolic links and submodule references need an exact match.

A member may have branched from the lead before the lead's starting
commit reached the default branch as a squash. Chord looks back only as
far as the default branch recorded at the start of the run. The lead's
change must have been absent there and present in the parent of the
member's squash. The two squashes must have landed in that order.

Chord follows each changed file from the landing through later commits.
When a file disappears, Chord looks for a rename among files added in
the same commit. A file renamed by the work itself is compared with its
contents under the old name. The latest version that clearly contains
or undoes the change decides whether it still counts as merged.

Restoring the original file or lines, or removing a file the work added,
brings the work back into review until the change lands again. A later
edit to the same lines or removal of a file that existed before the work
began leaves merged work merged. An earlier approval cannot cover extra
work the merge omitted or the default branch later undid.

A conflict in one part of a file can leave changes elsewhere that still
apply. Chord keeps the default branch's lines at the conflict and checks
whether applying the rest would change the file. Edits to neighbouring
lines can hide a restoration or the removal of an inserted line, even
across commits. Later work on the default branch that replaces part of
the change can also bring the folder back into review. The user can
waive the approval in the window.

Chord compares the folder's net change. A commit that takes part of it
back can leave a smaller change already covered by the same squash.
Separate commits that together brought in the work can still match the
current files as described below. Once those files differ, Chord does
not combine commits to prove a historical match.

The search follows at most 8,192 first parents and checks up to 128
commits that touched any required path. It checks up to 512 paths and
compares text files up to 2 MiB each. It checks a 750 ms time budget
between steps and before accepting a match. Reading the history to find
the shared base and confirming the remote take additional time. When the
search reaches a limit, the change stays in review and the approval explains
why. The next reading retries a search that ran out of time. Chord reuses
completed results and fixed limits for the same commits and tree.

`gates` and the refusal name merged folders. An edit there brings the
folder back. When no folder remains, the approval still judges the lead's
folder, so a change nobody approved still has to be.

An approval records the commit the change counted from in the folder it
was read in. It stands while the change, its lines placed in that commit's
files, is the one approved. Lines the default branch brings in above or
below afterwards leave those places as they were. Lines it brought in
before the approval are in the files the reader saw, so moving the work's
lines across them puts it out of date.

After a rebase or merge, the base is the newest commit shared by the
checkout and the remote's default branch that Chord knows about, provided
it shares history with the starting commit and is neither that commit nor
one of its ancestors. This includes a commit on the default branch after
a squash of the starting commit. The paths changed count from the new
base too, so the branch's own paths do not trigger an approval limited to paths. Local
branches cannot move the base on their own.

Where the new base leaves nothing changed and contains the starting
commit, Chord still shows the whole change from the starting commit.
Otherwise the change in a checkout moved onto the default branch is
empty. In either case a clean, merged checkout keeps its approval when
applying the approved change to it would leave its tree unchanged. This
includes a squash that contains the approved work. A conflict or a change
to the approved lines puts the approval out of date.

An approval of an empty change stands while the checkout is clean and
the change stays empty after Chord leaves out landed commits. Once work
is on the default branch, Chord relies on
[push detection](#the-remote-a-run-follows). When Git records a push to
that branch during the run, Chord keeps the pushed work in the change
and the approval open. This applies to pushes from any folder of the run.
A push from a clone outside the run can leave no such record. Chord then
counts the work as landed once fetched, even if nobody reviewed it.
That cannot undo the push.

Work brought into a folder of the run counts regardless of who did it.
That includes an edit through an absolute path or a commit made with
`git -C` before the first member started there. An amend, rebase, reset
or branch switch can bring unreviewed work into the change too.

A file the change touches is left out of it where its contents and mode in
the checkout are already those on that branch, as Chord knows it and where
it comes after the commit the change began at, and a file taken away is
left out where that branch has none. That covers a branch the user checks
out in a folder of the run after it was merged as a squash, its commits
never on the default branch while its files are. A file the run changed
otherwise still counts, the rest of the change with it. Where that leaves
nothing changed in a folder, the folder is merged, as above, and keeps no
approval open; its change is still the whole of it, so an approval given to work that
reached the default branch stands. What the remote holds counts only once
fetched.

Chord cannot establish a checkout's starting state from commit dates or
Git's logs. A project opened later, a checkout Chord could not read and
a run begun without that record can therefore include unrelated work.
While an approval has not been given yet, evidence of older work can
prompt a warning. This includes an older commit, edits recorded at the
start, or pending files in a checkout whose files Chord could not read
at the start. A clean checkout gets no warning just because Chord ran
out of time to read its files. The warning names the folder in `gates`,
the hand-over refusal and the lead's held stop.
The lead still asks for the verdicts the approvals name and waits for them.
A yes from the approver settles it. For unrelated work the
user can instead waive the approval in the window.

Measuring the change by its lines has two weaknesses:

- When the default branch adds lines without taking any out, lines the
  work adds at that same place read the same whether they stand before,
  among or after those additions. Resolving a conflict there either way
  keeps the approval, as does a later edit moving the work's lines across
  the additions. When the branch replaces earlier lines, putting the
  work's lines before the replacements counts as a different change from
  putting them among or after the replacements.
- What came in from the default branch is not reviewed together with the
  work, so a rebase that keeps the approval may put the work beside code
  it was never read with.

Where the default branch changes the lines right beside the work's, or
its edits make git pair the lines differently, a rebase can put the
approval out of date though the work is as it was.

A member that only reads may read the change in its own folder or worktree,
with the change checked out there. A verdict naming that folder is on the
change in the run's folder whose tree it has, or failing that the one whose
change, placed in the files the member's folder counts from, is the change
that folder has. The approval then records the commit the member's folder
counts from, since those are the files it read the lines in. So a member
that read the work before a rebase approves it after one, however a
conflict there was resolved, and a member whose folder is on a newer main
than the run's goes out of date when the work's lines are moved across
main's lines it read. It is refused when its folder has the change in none
of them, or in more than one, which then names the folder it is on. `gates`
tells such a member which change its folder has.

Paths are measured from the run's folder, the one the lead started in, the
paths the plan names, the paths an approval names and its globs alike. In a run
started in a subfolder of a repository, `src/app.rs` is in that subfolder,
and a path outside it begins with `../`.

A verdict names what it was given on: the plan's version, or the change's
hash and, when the work is in more than one folder, the folder. A verdict
on a plan or a change that no longer stands is refused, and the member
reads it again. An approval goes out of date when what it named changes
after it, so an edit in a member's folder puts the approvals of the change
there out of date. A rebase on main that leaves the work's lines as they
were keeps the approval: a clean one, and one whose conflicts were
resolved without touching them. A conflict resolved by altering them, or
main changing a line the work replaces, puts it out of date.

A verdict recorded on a folder's tree, a hash of all its files, by a
Chord that measured the change that way, stands while the folder has that
tree, and a rebase puts it out of date.

An approval stands as one of:

- **Waiting**: not approved yet, or changes were asked for;
- **Approved**: approved on the plan or the change that stands;
- **Approved, kept**: approved, then changed, and the lead kept
  it for the change as it is now, with a reason;
- **Out of date**: approved, then changed;
- **Waived**: the user let it pass, with a reason, for the plan or the
  change as it was then;
- **Not needed**: it names paths, and neither the plan nor the change
  touches any of them. An approval whose change cannot be read stays needed.

An approval of the change stands in each folder the change is in, and counts as
approved only once it is approved or kept in each of them. Kept in one and
approved in another, it stands kept.

An approval whose approver has asked for changes as many times as it may takes no more
verdicts and waits for the user, who may allow it another round or waive
it (see [another round](#another-round)). On the change it counts its asks
in each folder on its own: a folder where it reached its limit waits for
the user, and takes no verdict or keep, while it goes on in the others. A
folder it no longer judges, because the folder is gone or nothing is
changed there any more, adds its asks to every folder it still judges,
unless its last verdict there was a yes or its work is merged, so
moving the work to another folder does not start its rounds again. It
waits for the user as a whole once every folder it holds in has reached
its limit. The `gates` tool and the window say which folder waits, and
the `gates` tool names how many times each approver asked for changes of the
rounds the run allows it, "asked for changes 2 of 5 times".

Rounds bound one review, not the run. They count from the last time the
approval let the work through, on the plan or in a folder: a yes there,
or the user's waiver of the work there. While that yes or waiver
still stands, the approval shows the rounds that led to it. Once the plan or
the change moves on, so the approval is out of date or the waiver no
longer covers it, the rounds start over and the next change is reviewed
with all of them unused. Asks and allowed rounds from before a pass in a
folder carry to no other folder. A pass in the folder they carry to ends
them only when they already counted there, so moving the work of a folder
that waits for the user into one approved while that folder was
judged on its own leaves the approval waiting for the user. A folder an
earlier waiver let through counts from that waiver even once a later
waiver, which did not name it, replaced it. A folder where the approval stands, given or
kept, takes verdicts even when the asks carried to it reach its limit,
but a yes given there then ends none of them: they go on counting
there, so work moved in from a folder that waits for the user still waits
for the user. A yes in a folder below its limit ends the asks
carried to it, since Chord cannot tell whether the work they came with is
already there, so work moved in after it from a folder that asked fewer
times than the limit starts with all its rounds unused.

Approvals stay with a run. Only the user can waive an approval or allow another
round. The [window](#in-the-window) accepts a waiver with a reason while
the approval holds. Once it waits for the user, [any paired phone](phone.md#team-approvals)
can also waive it or allow another round. Each decision records the time
and the work it covers, and a waiver records the user's reason. The
record identifies a phone or a window and the device authenticated by
the connection, where there is one. Device identifiers stay on the
computer. Earlier records can lack that attribution.

A waiver covers what the approval judged when it was waived, the way a
yes does: the plan, or the change in each folder the approval judged
then, a rebase that keeps the work's lines keeping it. Once the plan
changes, a change it covered moves on, or a folder it did not cover is
judged, the approval stands as its verdicts have it, Waiting, or Out of date
where it had been approved, and says the waiver was for an
earlier plan or change. Building or handing over is held again until the
work is approved or the user waives it again. A waiver given before
anything changed covers only that. A waiver is refused while a change
the approval judges cannot be read, since it could not say what it covers.

The window sends with the waiver what the approvals showed when the user was
asked why: the plan's hash, and the change in each folder with the commit
it counts from. A waiver is refused when the plan or a change the approval
judges is no longer what was shown, a rebase that keeps the lines
counting as the same: the window reads the run again and says the work
changed, so the user looks again first. A waiver from a window that sends
none of it is refused, asking for Chord to be updated.

While the waiver is out, the Waive button reads Waiving… and is pressed
once, and the reason cannot be edited. Cancel and Escape close the popover
at any time. The popover closes as soon as Chord has recorded the waiver,
and the window shows the approval waived, the count with it and the line
without its hold at once, from what Chord answered, while the run
is read again behind it, which can take long for a large run. The window
says quietly that the run is being read until that read lands, and what it
reads takes the place of what was shown. A refusal shows its reason in the
popover at once, and the next try names what the approvals show then.

A waiver recorded by a Chord from before waivers named what they cover
covers nothing, and a Chord from before reads a waiver given since as
none. Where both kinds are kept for an approval, the later one is read. Each
waiver names the run and the approval it was given in, so one an older Chord
leaves behind when it removes a run passes no approval of a later run. A run
an older Chord ended and began again is the same run to it, so a waiver
given before it ended still stands there, for what it covers, and so does
a round the user allowed before it ended. Where a Chord from before
passes begins an ended run again, it drops the run's waivers but keeps the
passes they recorded, so a later Chord counts an approval's rounds there from a
waiver that no longer stands.

### The remote a run follows

The sessions of a run can move the repository's `origin/main`, change what
its `origin/HEAD` names and point `origin` elsewhere, so Chord takes none of
them at their word. When the run begins it records the remote the lead's
folder follows, the remote's address, its default branch and the commit that
branch was at there. The run follows that branch at that address for as long
as it lasts, whatever the repository says later. The remote is the one
`remote.pushDefault` names, else `origin`, when its address is not a path.
The default branch is the one the repository's own `origin/HEAD` names as the
run begins, which a clone sets and a later fetch may leave as it was, else
`main`, else `master`. Where the remote's default branch was renamed since,
`git remote set-head origin --auto` before the run begins sets it right. The
remote a branch tracks is not followed, so in a fork
whose work tracks another remote, such as `upstream`, a rebase onto that
remote's main puts the approval out of date.

Once the branch here moves past the commit last known, Chord asks the remote
at the recorded address what it holds, with `git ls-remote`, and takes the
branch as it is here when the remote's is the same or comes after it. What was
taken is kept with the run and needs no asking again, so a remote that is out
of reach later changes nothing already known.

Where others merge to the branch all the time, the remote is mostly at a
commit not fetched here yet. Chord then fetches that branch's objects from
the recorded address, to see whether the commit known here is on it. This
moves no branch or tag, leaves `FETCH_HEAD` and where a shallow clone is cut
off as they are, and needs git 2.29 or later. It may take up to two minutes,
which no reading waits for: the approval holds, says that Chord still waits for
the answer, and the next reading once it is done has it. A fetch that takes
longer is ended, and Chord fetches nothing from that branch for the next ten
minutes, while it still asks where the branch is, so a `git fetch` of one's
own settles it at once. Git may leave what it had downloaded by then in
the repository as a file named `tmp_pack_` and some letters under
`objects/pack`, which `git gc` removes once it is two weeks old and
`git prune` at once.

The remote is asked once about each commit the branch moves to, whatever
comes of it, and again only after a fetch in a folder of the run or once
Chord was started again. It is asked with no prompt of git's own, but an SSH
agent that asks the user about each use of a key asks for this one too, and
once more for a fetch. The window and the `gates` tool wait for the answer, for
15 seconds at most. A hook, such as the one that holds the lead's stop, waits
2 seconds and then holds while the asking goes on.

What is new on the branch counts as the run's, and is held by the approval, where:

- the remote does not answer within 10 seconds, cannot be reached, or has no
  such branch. `git fetch` once it can be reached has Chord ask again;
- the branch here is not what the remote holds, or the remote has moved on
  to a commit that Chord could not fetch, which a fetch sets right;
- the remote was given another name here, or removed. The approval says the name
  to give it back where a remote at its address has another;
- git's settings for reaching the remote, such as `url.<base>.insteadOf`,
  `core.sshCommand` or a credential helper, are not those it had when the
  run began;
- a commit on it was pushed to it, since the run began, from the
  repository of a folder of the run. Worktrees share git's record of a
  push, so one the user made from the same repository counts as well. It
  holds for the rest of the run;
- git's record here of how the branch moved has a gap, does not go back to
  the run's start, or is not kept, as with `core.logAllRefUpdates` off;
- the run follows no branch: none was known when it began, or a Chord that
  records none began it.

Nothing in a repository counts as merged, old or new, while it has
an `info/grafts` file, or its `shallow` file is not as it was when its folder
joined the run. Both can have git give a commit other parents than its own, and
so show a reviewer another history than the real one. `git fetch --depth` and
`git fetch --unshallow` change the second. Chord itself reads which commits come
before which from the commits alone, so neither file, a replacement under
`refs/replace` nor the commit-graph file can make work count as merged, also
where one is there only for a moment.

While an approval of the change is open, the hand-over's refusal, the lead's held
stop and the `gates` tool say which of these it is and what clears it.
A yes from the approver clears it in each case.

These checks do not prove that work on the default branch was reviewed. The
end of [what a run holds](#what-a-run-holds) lists the ways past them, and
branch protection on the remote is the real check for those.

### Work in another repository

A member may work in a repository other than the lead's, in a checkout or
worktree of it. One that shares history with the commit the run began at,
such as a clone of the lead's, is measured as the lead's own: what counts as
merged is what the lead's repository has fetched. Where a clone has fetched
newer commits of the default branch they are in its change, and `gates` says
to run `git fetch` in the lead's folder.

Starting a member in a second repository to remove a merged worktree
leaves the user's own feature branch out of review when the main checkout
still matches the start.

For a changed checkout Chord checks for merged work against the
repository's own remote. The usual base is the newest commit shared
with that remote's default branch. A rebase on that branch moves the
base. A clean checkout on that branch has no change.

On the same branch, while it still contains the starting commit,
Chord counts from that commit when it follows the usual base or when
there is no known base. Files already on the default branch still drop
out of the change. A different branch or rewritten history uses the
usual base. Changing a checkout with pending edits can bring those edits
into review together with the new work. Staging a change and restoring
the working file can leave work in the index even when the working files
show no change.

The run's sessions were at work before that member joined, so nothing the
repository says of itself by then is taken on its word: not where its
remote's branch is, nor when it got there. The remote, its address and its
settings are recorded when the first member joins there, and hold for every
member that joins there later. The branch counts once the remote at that
address has the commit the branch is at here, and git's log shows no push to
it from a repository of the run since the run began. The joining waits for
none of this. The next reading of the run asks the remote, with the same
limits as for [the lead's](#the-remote-a-run-follows), and once it has
confirmed the branch that is kept, and the branch is followed on from there
as the lead's is.

Until then, or where the remote cannot confirm it, every file counts as
new unless Chord can use the checkout's starting record. Chord cannot
confirm a branch in the following cases.

- a push to that branch since the run began, by git's log in a repository
  of the run. One from before the run holds nothing, as where the owner
  pushes to the default branch from the same clone. One whose date cannot
  be read holds;
- a remote that was there when a member joined and has been removed since
  before it confirmed the branch;
- a repository whose default branch Chord could not read when the first
  member joined there: its remote's address is a path, that branch was never
  fetched, or it is a copy without a remote of a repository the run already
  works in. The same goes for a repository put where a member joined in a
  folder that was in none, or that shared no commit with the lead's, unless
  it is a worktree of a repository the run already works in, which counts as
  the rest of that one does. This stands for the rest of the run. A remote
  added, changed or fetched since may be the sessions' own making, so it is
  never asked, and only a yes from the approver or the user's waiver clears it.

For a branch that was confirmed, `gates` names the branch and the remote's
address beside the commit the change counts from, with line breaks and other
characters that do not show written as their codes. Check the address: one
changed before the first member joined there is the one Chord asks.

A repository with no remote can use the same starting record. Without
one every file counts as new. A remote added later changes nothing.
An ongoing run keeps any base already recorded when a member joined
a repository with no remote.

A member recorded by a Chord that measured only the lead's repository has no
commit to count from. It is given one in the same way, with the remote
recorded when the run is first read. Where there is none to record then, it
is given none for the rest of the run.

An approval or waiver given on every file as new does not cover the change
counted from a commit found later.

### Another round

An approval that waits for the user can be allowed one more round instead of
waived. An allowance passes nothing: it raises the approval's limit by one,
so it takes verdicts again. A yes in the allowed round
gives the approval, and another request for changes brings it to the new
limit, where it waits for the user again. Each round is allowed on its
own, with no reason asked and no cap on how many.

One allowance raises the limit in every place the approval waits for the user
in: the plan, or each folder where it reached its limit, and not the
folders where it goes on. A folder the approval no longer judges carries its
allowances to the others as it carries its asks, but each click counts
once in a folder, however many of its allowances reach it. From the run's
line the window sends what the approvals showed, as for a waiver, and an
allowance is refused when the work changed since. From the start tool it
is given for the approvals as they stand, since the question shows no work.
Either way it is refused when the approval does not wait for the user, and
when it stands waived; two clicks at once allow one round. Once given it
does not lapse when the plan or a change moves, since the round is meant
to read the change that follows; what the approval judged then is kept for the
record only. A waiver that covers what the approval judges wins over an
allowance, and an ended run that begins again drops its allowances with
its waivers. Once the approval lets the work through, its allowances end with
the rounds they raised, and the next change starts with none.

The user can also allow a round by answering the start tool. A lead
that starts a member, resumes one with
a prompt or sends a line to a finished one, where the member's agent
is the approver of one that waits for the user, is asked about first, the round
named against the rounds the team allows: "Reviewer asked for changes to the
change 3 times, and its approval waits for you. Allow round 4? The team allows
3 rounds." The choices are Allow round 4 and Stop here. A yes allows the round and lets the start through;
a no refuses it, and the lead is told to ask the user how to go on. A
Chord from before allowances ignores them and reads the approval at its
limit, where the user can still waive it.

### Keeping an approval

An approval that a later change put out of date can be kept by the run's
lead with the `keep` tool, with a reason in one sentence, so a follow-up
the reviewer named or a change in no behaviour, such as a rename, a comment
or formatting, needs no second look. The lead is told to keep for those
and to ask the approver again for a change in behaviour, for anything
that touches what the agent flagged as a risk, and whenever it is unsure.
It is told as well to ask for a review once the change is whole, with all
of a verdict's findings fixed, rather than after each batch of fixes or
each rebase.

The lead keeps an approval only where:

- the approval is of the change, never of the plan, which is read again
  whenever it changes;
- its last verdict in the folder named is a yes, and the
  change has moved on from it, so nothing is kept that was never approved,
  that asked for changes after, or that stands approved already;
- the keep names the change the lead read, by the hash the `gates` tool
  shows, and the change in the folder is still that one, so a change that
  moved on after the lead read it is not kept;
- the approval was not kept before: it is kept once, and after
  that the lead asks the approver again, so one review never stands in
  for a series of changes;
- the user has not waived it, and its approver has not asked for changes as
  many times as its rounds in the folder, so an approval waiting for the user
  there stays the user's;
- agents and teams are switched on, and the run is going on.

An approval out of date in more than one folder is kept in one at a time, and
the keep names the folder. Each keep records the lead, the time, the
reason, the yes it keeps and the change it was kept for, and holds
for that change alone: the next edit puts the approval out of date again, and
a rebase that leaves the work's lines as they were keeps it as it keeps a
verdict. A Chord from before keeps reads a kept approval as out of date.

An approval of the change records the folder's tree as well, with the
commit the change in that tree counted from, written to the repository's
objects with an index of its own, so the user's index, branches and files
are left as they were. While the approval is out of date, `gates` names the
`git diff` from that tree to the folder's tree now, to run in the folder,
and the lead reads what changed since the approval before keeping it.
Where the folder's base moved since the approval, as a rebase on or a
merge of a newer default branch moves it, a diff of the two trees would
hold everything the new base brought in as well. `gates` then says the
base moved, from which commit to which, puts each tree in a commit of its
own on its base, in the repository's objects and on no branch, and names a
`git range-diff` of the two, so only what changed in the work shows.
`git range-diff` shows a binary file as the same however it changed, so
`gates` names the binary files either change touched that differ since
the approval, with the `git diff` of those files alone between the two
trees. Git
clears away a tree nothing refers to after a while; `gates` then says the
tree approved is no longer in the repository, and the lead reads the
whole change. The lead reads the whole change as well where the approval
recorded no tree, as one from a Chord before trees were recorded, or
where the base it was given on is no longer in the repository.

A yes can name follow-ups: small things left to fix that need no
second look. They are kept with the verdict and shown by the `gates` tool
and in the approval's record, and are what the lead keeps the approval for
once they are made. The user's waiver is unchanged: only the user waives an
approval, and only a waiver passes one that holds without a yes.

### Handing over

The lead records that it hands the work over with the `hand_over` tool,
with one line of what it hands over, such as the pull request it opened.
Its instructions tell it to make the call as it reports the work done once
every approval stands, and not to ask the user something. The window then shows the
run as done and handed over, before its work is merged.

A hand-over is refused while an approval is open, while a change it would
record cannot be read, and while agents and teams are switched off. It
records the plan and the change in each folder an approval of the change is
judged in, as a waiver does, and stands while those are what the run has.
It is taken back when the work moves on: a new plan, a change to the work
in a folder, or a folder it did not record. Starting a member that changes
files takes it back as well, and so does sending more work to a member that
changes files; opening or continuing a member's row in the window leaves it.
While an approval is open, such as one the lead adds afterwards, the run does
not read as handed over. A rebase that leaves the work's lines as they
were keeps it, as it keeps a verdict, and an ended run started again keeps
it while the work is what it handed over. A later call records the
hand-over again, in place of the one before. The `gates` tool says whether
the run stands handed over. A Chord from before hand-overs reads the run
as not handed over.

## Reviewer usage limits

An approver that reads only may have ordered fallback choices in its
[agent settings](settings.md#agents). Only an exhausted-usage
refusal reported by the harness advances the list. Model text, crashes,
network errors, lost sign-ins and refusals do not.

Chord stops the limited attempt and its outstanding tools before another
starts. The replacement keeps the role, read-only hold, permission bound,
approval, round, scope, worktree and plan or change. It receives the brief and
recorded findings and evidence, with no conversation transcript from the
other harness. Reviewers can save partial evidence with `review_notes`.
Without saved notes, the replacement reads the whole scope again.

A takeover uses no round. A completed verdict is not retried on another
choice. Its reviewer may revise or withdraw it, as with any other review.
An owning attempt follows the ordinary reread rules when the plan or change
moves; its recorded scope follows the accepted verdict. A limited, held or
replaced attempt cannot give a verdict; a limited one the user takes up
again before another starts owns its review once more. Ownership and takeover are decided
atomically. The record signs the verdict with the harness, model, effort
and account that actually gave it. Opening or continuing any conversation
remains possible, including on another model, with the read-only hold.

Attempts survive a restart. When no choice can run, the approval stays pending
and lists known reset times. Chord wakes once at the earliest known reset
and tries eligible choices in order, without polling the provider. The wake
checks wall time so sleeping the computer does not extend the wait. Unknown resets wait
for an explicit retry. A declined start also waits for Retry review in the
approval's detail. Accounts follow the ordinary inheritance rules unless the
list explicitly names another account; exhaustion never rotates accounts.

Only reviews that reached a usage limit show an attempt record. The approval's
line and detail say which model took over and why. The lead
receives that reason through its tool news and can read the attempt record
with `gates`. The session row receives no takeover label, toast or unread
mark. The limited conversation does not also resume itself at the reset,
and the lead receives the takeover result instead of an old limit wait.

## In the window

A session is started as a team's lead by picking the team in the
composer's agent list, under Teams, or in the
palette's New session, under Teams in its As step or under `Leading which
team` as the line is typed on. Both lists show the team under the cursor
beside them as its flow: Lead, Plan, Build and Hand over, each with who
does it and the model it starts on, the approvals under the step whose
result they approve, and the members the lead can also call. In either list, typing `team`
finds every team, and words of a team's name, with or without `team`, find that team. The panel names the team over its flow and says whom the user talks to: "You talk to the lead. It hands over when everyone has approved." Each team also says in one line who builds and who approves, such as `Developer builds,
Reviewer approves`. More than two approvers are counted, with `up to` where one of them is asked only for some paths. Where nobody approves the change, it says so: `Developer builds, Reviewer approves the plan`. Its chip
names the team, and the session keeps it once something is said, after
the window opens again too, until another pick leaves it. Until then the flow stands above
the composer as one line, or as the team's summary where the line has
no room for its steps, which opens to the whole flow, and the model
chip shows the model the team starts its lead on, which can be changed
before the first message and after it. A session picked that way leads
the team's run and never joins another as a member.

A session leads one team at a time, and the list offers the teams after
the first message as well, while the session is at rest and waits on no
answer from the user. While the agent waits on an answer, a team says to
answer the agent first, since the run the change lets go would leave the
request unanswered; while a turn runs otherwise, a team says it can be
picked once the turn ends. Picking one then is not
asked: the session starts again on its conversation as the team's lead,
and the run begins there. The team's flow beside the list names the
session as its Lead where the team names no agent for it, and says under
the flow where the run begins, how many files not committed count as its
change, and, for a team with a builder, that the session then reads only
while the builder builds. The agent the session worked as is dropped, as
picking a team before the first message drops it; a team whose lead names
an agent applies that agent. The model and effort stay as they are, since
a team's lead model applies only to a fresh start. The thread says
`Leads <team> from here` with the time, drawn as the line where a resumed
run begins, and until the next message the run stands at Plan. Opened, its
Build step says it already holds the files changed before the team
joined, until it has built. The team taken up, or left, is kept for the
session's conversation, and so are where its run stands, what its Build
step says, and that its run begins here until a start of it goes through,
so the window opening again, or the app started again, goes on with
them. The lines in the thread are kept for the conversation too, and are
drawn again where they stood among what was said, placed by the window's
clock against the times history carries. Going back in the thread leaves
them, as it leaves the team.

While a team leads, the list starts with No agent, and the team in use is
ticked. Picking another team, an agent or no agent ends the run first.
While the run is on and not handed over, that is asked once, in the run's
line above the composer, as End run asks: what is still open and that
the run no longer waits for it, and what begins, with End and switch for a team and
End run otherwise; Cancel keeps everything as it was, and a turn that
starts meanwhile closes the ask with nothing changed. The flow of another
team beside the list says the same before it is picked. Once handed over,
the run ends without asking. A switch begins the next team's run from the
commit at the switch, so the earlier run's work that is not committed
counts as the next run's change, and once the earlier run has ended the
thread says it in one line, `Left <team>, leads <team> from here`. Where
the run cannot be ended, the session leads its team as before, with its
run as it stood, and the thread says nothing of it. Leaving for an agent
or no agent says `Left <team> here`, the line above the composer goes,
and an agent picked works from the next message. On the Agents tab a
team reads as its flow, Lead, Plan, Build and Hand over, with each
approval under the step whose result it approves; with no teams in use,
the tab offers the shipped teams to add, then a blank one.

A session in a run, its lead or a member, shows one line above the
composer, for a lead in the place of the flow once something is said: the
run's steps in order, Plan, Build and Hand over, with the approvals of the
plan and of the change between them, the step the run is on marked, and
who does what there. A run whose approvals all stand rests at Hand over
until its lead records the [hand-over](#handing-over), when the line says
Done · handed over, or until its work is merged, when it reads as done. A
builder at work again puts the line back on Build. While the lead is not
running no step is marked, except a recorded hand-over that stands, which
reads Done · handed over without a live lead. Where nobody is at work on
an approval that holds, the line gives why it holds, and when none holds
and the lead kept an approval, that it did and why. An approval that waits for
the user is named on the line, with Allow round 4, or the round that comes, and Waive beside it. The
step is read from the plan, the approvals, what changed in the run's folders
and which of its sessions are at work, so it goes back to Build while the
builder fixes what a review found.

The closed strip stays one row high. As space narrows, finished steps
shrink to checks, then only the current step remains. A finished run
keeps all its checks. The buttons stay in view. The words between the
steps and the buttons end in an ellipsis where they no longer fit.
Pull request and issue links show the repository and number, such as
`chord #991`. Other addresses show the host and a short path. Hover over
the words or open the strip to read the full text and addresses; an open
strip repeats the words only where the line above does not hold them whole.
Screen readers get the full text and step names at every width.

The line opens to the team's flow, top to bottom: who plans, with the plan
to open, each approval with how it stands, who builds and on which model,
and the hand over, which once recorded names the lead, when it handed over
and its line of what it handed over. An approval that holds offers Waive, which
asks only why, in 500 characters at most, and one that waits for the user
offers Another round before it. This lets a pending request for the
round proceed. Without a pending request the lead hears "I allowed
Reviewer another round on the change." from the user after its turn.
Waiving closes a pending request and tells the lead the user waived
the approval and no new round is needed. An approval that holds after its approver asked for
changes, short of its limit, says under its row the round it is in of its
rounds, "Round 3 of 5". While the allowed round is read the line says so,
its row says "Round 4, allowed by you after it asked for changes 3
times", then "Approved in a 4th round you allowed", and its record notes
when the latest round that counts was allowed. An approval whose
waiver was for an earlier plan or change reads as its verdicts have it,
Waiting or Out of date, says under it that it was waived for an earlier
one, offers Waive again, and its record says the same. A kept approval reads
Approved, kept, beside a check in a shield rather than the bare
check of one given on the change, and not in its colour. The lead's reason for a keep shows under
it, naming the folder kept in where it is judged in more than one.
An approval with a verdict opens its record: which agent approved or asked for
changes on what, the findings, the follow-ups, the lead's keep and when it
was made, how many times it asked for changes, in the folder it asked most
in where it is judged in several, and the rest behind Details, with Copy
summary. An approval judged in several folders lists how it stands in each, and
names a folder where it waits for the user. A member whose lead has no row
in the window offers End run, which asks first and then ends the run by
its lead, and says so when the run cannot be ended. The line is read again
when the run moves, once for a burst of moves, after a waiver, an allowed
round or End run, when the session comes into sight and when a turn ends.
A read that takes more than 0.8 seconds shows a ring beside the arrow.
The ring stays still with reduced motion.
A running lead that has been spoken to and whose chip names a team, read
to be in no run, says on the line that nothing is held. Where the window
read it in its run, the line says the run has ended and holds again from
the session's next start. Hover over this message or open it with Enter
or Space to read it in full. Where the run cannot be read, the line keeps
what it last read of it. With nothing read, a lead spoken to whose chip
names a team, or a session the window read in a run, says on the line that
the team's run can't be read. The line opens to what that holds and to the
core's own words for why, with a button that copies them. End run says, when it asks, that
the approvals hold again if its lead is started again.

While a lead waits on approvals nobody is reading, the line gives the
reason handing over is held, so a Codex lead sent back to work is going on
for the reason the line shows.

In the sessions pane, the lead's row names the step the run is on, with how
many of that step's approvals stand, and the team, and says Done · handed
over once the lead recorded the hand-over or the work is merged, a
recorded hand-over also while the lead is not running. While an approval
waits for the user the row says that in place of the step and the count,
and its dot is a ring. A
note of the lead's that is unread is shown instead. The row of a member
says what it is doing in the run, such as reading the plan, builds next or
approved the change.

## Switched off

Agents and teams can be switched off on the Sessions tab of the settings.
Off, nothing offers a team or an approval, and no team's run begins. A run
already going on is kept as it is but holds nothing until they are on
again, when it holds as before: work it held when they went off goes
through. Nothing is deleted. See
[agents and teams](settings.md#agents-and-teams).

## The run's tools

A session in a run has tools of the run beside
[Chord's](hooks.md#the-agents-tools), listed only to the run's sessions:

- `plan`, for the lead: writes the plan, in Markdown, with the paths it
  touches, in place of the one before, which puts the approvals of the one
  before out of date;
- `gate_add`, for the lead: adds an approval by one of the team's agents, on
  the plan or the change, on some paths or always;
- `keep`, for the lead: keeps an approval of the change that went out of
  date, for the change's hash it read, with a reason, as
  [keeping an approval](#keeping-an-approval) says;
- `hand_over`, for the lead: records that it hands the work over, with one
  line of what it hands over, as [handing over](#handing-over) says;
- `verdict`, for an approver: approves the plan or
  the change it read, with any follow-ups that need no second look, or
  asks for changes with findings that say what must change, on each approval that is
  its agent's to give;
- `gates`, for every session in the run: the plan, its version and hash,
  the hash of the change in each folder and the commit it is counted
  from, and each approval's agent, when it holds, how it stands and why, the
  last verdict's findings and follow-ups, the diff since one that
  went out of date, the lead's keep, whether the run stands handed over,
  and the agents the run may start now.

Which of them a session is given is read from the run's record alone, with
none of the run's folders, however large they are: an agent goes without
every tool of a server that takes too long to list them.

## What a run holds

The holds stop a session's mistakes, not a session set on getting round
them. A repository that must not take an unreviewed change needs a check
of its own first, such as branch protection, and the holds as well.

While an approval of the plan is open, waiting or out of date, **building** is
held: the lead does not start or send work to a session that would change
files. While any approval is open, **handing over** is held: the lead does not
stop once something the approval is for was done, and no session in the run
pushes, or opens or merges a pull request, from whichever folder it works in.

A push or a pull request is judged by what it sends, where its own words
name that plainly and the command line runs nothing else: the branches a
`git push` names after its remote, the folder of
`git -C <absolute folder> push <remote> HEAD`, or the one `--head` of
`gh pr create`. Only `cat`, `head` or `tail` may take its output through
a pipe, writing no file. A branch is looked for in the repository of the
folder `git -C` names, and with no `-C`, only while every folder of the
run is in one repository. Such a push is held only by an approval of the plan,
or by an approval of the change that is open in a folder on one of those
branches. Any other hand-over is judged in every folder: a push that
names no branch or names `HEAD` without a folder, one with an option
Chord does not know, one in a line that runs another command, such
as `git merge b && git push origin main`, one sent by any other program
or through `sh -c`, a branch no folder of the run is on, and every
merge of a pull request. Chord does not hold a push it can identify as
coming from a repository outside the run.

A branch no folder of the run is on can carry work no approver
has seen. Chord checks its tip against the confirmed default branch
and the starting commits and local branch tips recorded in that
repository. A commit in any of those histories needs no further review.
New commits on a branch the owner already had are subject to review.

For other tips, an approval limited to paths applies when the plan or the
branch's change touches those paths. Chord compares the tip with the
latest known starting commit in its history. That can be the newest
commit it shares with the confirmed default branch. Work brought in
by merging the default branch then stays out of the comparison even
after the default branch moves on.

The approval also applies when Chord cannot establish the starting commit
or read the comparison. A merge of two starting commits that diverged
can leave Chord without a single starting point, so the approval can still
hold even when neither side changed its paths.

Each approval of the change that applies needs a standing waiver or a yes to
the tip's exact tree in that repository. The latest verdict on that
tree for that approval counts. A later request for changes to it cancels
the yes. A clean rebase can keep a folder's approval while changing
the tree, so pushing after leaving that branch can still require review.
Approved branches in a stack can go together once the current folders
have their approvals. An open approval on an upper branch can still hold a push
of a lower branch that no folder is on. A run begun on an older version
may lack starting tips or the repository for an approval. Chord can
use only the history and approvals it can place in that repository.
A team with no approval of the change has no such check.

When the user waives an approval of the change, Chord records the local branch tips
and the commits checked out in the run's folders, by repository. For a
commit no folder of the run is on, the waiver must still stand and the
commit must be one of those tips or in its history in that repository.
Committing work after the waiver can therefore leave a push held once
the folder switches branches, even when the user waived the same edits
in that folder. A waiver with no recorded tips still covers the changes
in the folders where it was given.

Only commits go out, so a push or a pull request is held as well while
the files in a folder it may send from differ from that folder's last
commit, approved or not, except in a checkout that still matches the
start of the run. A push judged by its branch looks only at the folders on
it, and any other at every folder. Commit the work, or remove what should
not go out, and the hand-over is free. Uncommitted work does not hold the
lead's stop.

In a team conversation, Claude Code Auto, Codex Auto review and
Antigravity CLI Auto leave ordinary commands to the harness's own review.
Where the command hook is available, it checks whether the run
holds a push or a command to open or merge a pull request. Chord denies
a held command, gives the agent the reason and records the refusal for
the lead's stop check. There is no approval prompt for that command.
Read-only roles still apply.

| Hold | Conversation in Chord | Claude Code or Codex in a terminal | Antigravity CLI in a terminal |
| --- | --- | --- | --- |
| A start or a send that would change files | refused | refused | refused |
| A push or a pull request | refused by the command hook or when Chord receives an approval request | not held | refused before the command runs |
| The lead's stop | sent back once when work covered by an open approval changed or the lead tried to hand it over | not held | sent back once, whatever was done |

The last column's second and third rows need Chord's daemon.
Antigravity CLI conversations can start or join a run when the account
has [Chord's command hook](hooks.md#what-is-installed) and the daemon is
installed. Both terminals and conversations exclude `always-proceed`
and require `strict` on versions older than 1.5.24. Chord checks again
on resume. Antigravity CLI hooks are unavailable on Windows.

A Codex lead or member in Chord that reads only keeps its read-only
sandbox in Full access, and a command that needs more permission asks the user.
File changes are refused. An open approval still refuses a push or pull
request when Codex asks, with its reason sent to the agent and the thread;
once the work is approved or the approval waived, that request reaches the user. See
[permissions](../integrated.md#permissions).

Until Codex confirms the team's command hook, Chord asks for approvals
to come to the user. Chord warns when it cannot confirm the hook or
a command starts without it. Commands that need no approval can then
escape the command check, including `gh pr create`.

When Codex reports a review of a held command, Chord also requests a
turn interrupt. The reviewer can decide before the interrupt arrives.

For conversations started in a run, Chord sets
Git's hooks directory in the process environment. The pre-push hook
checks the run again just before Git sends the changes, including when
a script runs Git. Chord identifies the repository by the Git directory
Git gives the hook, even when the working tree is elsewhere. It uses
the hook's current directory when Git gives none. It checks the object
id Git supplies, following a tag to its commit. A push by commit id
gets the same checks as a push by branch. Chord checks every folder
for a deletion or an unknown source. It explains a refusal. A waiver,
a new verdict or leaving the run takes effect on the next push.

Once the push is free, the repository's pre-push hook receives the same
arguments and input. Other hooks go straight to the repository's hooks.
Git finds them using its own configured hooks directory or the default.
Git uses one hooks directory for all hooks, so Chord forwards even
`post-index-change` and `reference-transaction`. With `core.hooksPath`
set, [`pre-commit install`](https://github.com/pre-commit/pre-commit/blob/main/pre_commit/commands/install_uninstall.py#L111-L116)
refuses to install hooks. Run it outside the conversation.

The Git check guards against mistakes. A command can skip that check with
`--no-verify`, replace the hooks directory or discard the environment.
When available, the command hook still checks an explicit
`git push --no-verify`.
Opening or merging a pull request does not itself run a Git hook.

A start is held unless the session's agent only reads, or, for a session
resumed, the member it resumes only read. A send is held to the same rule
for the session it goes to. Both are refused by Chord's tools, so
they hold whatever runs the lead. A start is refused as well when the
settings cannot be read, since what the agent may do is not known.

A lead in Claude Code in Chord that only reads has start left to its mode,
since the run starts only the team's agents and holds a start as above, and
send and stop where the session they name is a member of its run, named as
[a team's run](#a-teams-run) says. A send or a stop to any other session it
started, which no run holds, or by a name that names no member, is asked
about as for any session that only reads (see [reading
only](../integrated.md#the-mode-a-session-starts-in)). Left to the mode, a
call is asked about where the mode asks for it.

In the lead's project the window lets the lead start a member of its team
without asking, even on another harness, when the lead leaves the account
to Chord. A start that names an account or goes to another project follows
the [usual rules](orchestrator.md#what-the-user-is-asked). The setting to
ask before every start still applies. Resuming a member needs no new
permission. An approval that waits for the user still asks before
[another round](#another-round), on a start or a resume.

A Codex lead in Chord is not asked by Codex before a start, or before a
send or a stop where the session it names is a member of its run, while
agents are switched on, including while it reads only in Full access.
Where the user's own Codex configuration gives one of these tools an
approval of its own, or gives one to Chord's server as a whole, that approval
decides instead. Until Codex gives Chord its configuration, or
where it gives none, these calls are asked as well. Any other call of them, and a Codex lead in a terminal, is asked as the
[approval policy](hooks.md#the-agents-tools) says, and the window's own
questions stand as for a Claude Code lead. In Auto review, Codex's reviewer
answers any of these calls that Codex puts to it.

A shell command hands the work over when git or gh is a command the shell
runs and it pushes, with `git push`, `git send-pack` or `git subtree
push`, or opens or merges a pull request, with `gh pr create`, `gh pr
new`, `gh pr merge` or a `gh api` call that writes to a pull request, a
merge, a branch or its files. The command is read as the shell reads it:
after assignments and redirections, inside an `sh -c` string, an eval or a
command substitution, in a here-document or a here-string given to a
shell, and after these commands only: env, command, builtin, exec, nohup,
nice, time, timeout, sudo, doas, stdbuf, ionice, setsid, caffeinate,
coproc, flock, watch and xargs. A command after any other, such as
`arch -arm64`, `op run --`, `mise exec --`, `direnv exec .`, `nix develop
-c`, `unbuffer`, `script -q /dev/null` or `bundle exec`, is not read. A word
that only mentions a push, in a message, a search, a file written from a
here-document or a commit message, does not count, and neither does a dry
run.

What is known only once the command runs counts when it may hand the work
over:

- a shell reading its commands from a pipe, a redirected input or a
  process substitution;
- git or gh given the rest of their words by xargs;
- a command or a subcommand named by an expansion such as `$tool`;
- a git command given an alias, or configuration to include, with `-c`
  for the one run.

A refused command says which approval holds it. A run that cannot be read
holds every such command.

The lead's stop is held in Chord: when it would end its turn while an approval it
can move holds the hand-over, and something an open approval is for was done
since it was last let stop, it is sent back once, told which approval holds and
to ask for the verdicts the `gates` tool names or to stop and ask the user.
Something an approval is for was done when:

- the files in a folder the approval holds in differ, or the commit checked out
  there does, whoever changed them: the lead, a member or the user. An approval of
  the plan holds in every folder of the run. A folder that joined the run
  since counts when it holds any change;
- an open approval was given a verdict, such as a reviewer asking for
  changes;
- a plan was written, while an approval of the plan is open;
- Chord refused the lead a push or a pull request.

Otherwise the turn ends without the lead being sent back, such as one that
only answered a question, though a change from before still waits to be
approved. So does one that leaves everything as it was at the last stop. The approval
holds a push and a pull request all the same.

Chord keeps how the folders stood with the run, so a restart loses nothing.
It reads them as the lead's first turn in the run begins, and again at the end
of each turn that completes and in which the lead is let stop. A turn that was
interrupted or failed, such as on a usage limit, moves nothing: what it did
counts at the end of the next turn. What a member, a background subagent or
the user changes between turns counts there too, so a turn that only answers a
question after such a change is sent back, once. Where the folders cannot be
read, or how they stood is not known, something counts as done. A run that
ended and is begun again is read anew at its next turn.

Where an approval of the change that holds is out of date in every folder it
holds in, each not kept before and not waiting for the
user, it is also told it may keep those approvals. On Claude Code
the conversation shows a notice that Chord sent the lead back to work,
naming the approval that holds. Stopping again ends the turn. It is not sent
back when every open approval waits for the user, or when the run cannot be
read. On Codex the lead goes on in a turn of its own, which the window shows
as part of the turn that stopped, and only a turn that answers a message and
ends complete is sent back: not one the user interrupted, one that failed,
or one Codex started itself, such as a compaction.

The holds on a Claude Code session hold its subagents too: Claude Code puts
a subagent's tool calls to the same checks as the session's own.

The following limits apply to the command checks. Git still runs the
pre-push hook when the command keeps the session's Git settings and
uses hooks.

- what a command line does before its hand-over runs: the line is judged
  on the folders as they stand before it runs, so a line that merges,
  commits or moves a branch and then pushes it is judged on the work as
  it was before the command began;
- a push from a checkout outside the run's repository, run there after a
  `cd` in an earlier command, that names a branch a folder of the run is
  on;
- a push or a pull request by any program other than git and gh that
  talks to the host, such as curl;
- git run under another name, as a copy or a link named otherwise, and a
  push made by a script, an interpreter such as Python, an alias or
  configuration set beforehand, or a command run on another machine over
  ssh;
- git given configuration by assignments before it, such as `HOME`,
  `GIT_DIR` or `GIT_CONFIG_*`, and a mistyped subcommand that
  `help.autocorrect` runs as a push;
- a command run by find `-exec`, by parallel, by `env -S` or by a trap,
  such as `trap 'git push' EXIT`;
- gh writing to a pull request or a branch in a way not named above, such
  as `gh api repos/o/r/pulls -ftitle=x`, `gh api graphql` with
  `createCommitOnBranch` or `updateRef`, or `gh repo sync`;
- a push or a pull request by a tool other than the shell;
- on Codex without a confirmed command hook, commands that run without
  asking for approval;
- on Codex, a command typed into a shell that is already running, such as
  `gh pr create` written into an interactive `bash` the session opened
  earlier: the hook sees only the command that started the shell;
- the lead's own edits, when the team lets it change files;
- a push or a pull request in a terminal session of Claude Code or Codex,
  and the stop of a lead in one;
- the run's database itself. Every session runs as the user, so one with
  a shell can write the database directly: add a verdict, a keep or a
  waiver, or act as another session of the run. Only the run's tools are
  held to the rules above.
- the window's own routes. A session with a shell can reach
  `chord-remote serve` as the window does, and so waive an approval or end a
  run, as it can write the store.
- a push to the followed remote's default branch that git does not record in
  a repository of the run. Git records one only when it is made to a remote
  by its name, such as `git push origin main`. One to the remote's address,
  such as `git push https://example.com/p.git HEAD:main`, one from a clone
  no session of the run works in, one made through the host's API, and one
  whose record was edited out before Chord next read the run leave none. In
  another repository than the lead's, one recorded under a forged date from
  before the run does the same as a record edited out. The work is then on
  the remote's default branch as if merged there, and is left out of the
  change once fetched. Neither does one made after the remote-tracking
  branch was moved by hand to the commit pushed;
- another address given to the remote of another repository, or other git
  settings for reaching it, before the first member joins there. Chord then
  asks that server, and `gates` names the address as git has it, which a
  setting such as `url.<base>.insteadOf` can still send elsewhere;
- a change to how the remote is reached that is not in git's settings: in
  `~/.ssh/config` or the SSH keys, in the `PATH` that git and `ssh` are found
  on, in those programs themselves, or in the machine's name lookup. A
  session that makes one can have another server answer for the remote.

The real check for pushes to the default branch is branch protection on the
remote. With a default branch that takes no direct push and only reviewed
pull requests, no work gets there unreviewed, whatever Chord was led to
believe.
