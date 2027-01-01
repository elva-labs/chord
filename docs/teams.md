# Teams

Choose a team to give one session responsibility for a task and have
other agents plan, build or review the work. You talk to the lead.

## Start with a built-in team

In a new conversation, open the plus menu and choose **Agent or team**.
Type `team` to see the teams. Pick one and send the task to its lead.

| Team | Who does the work |
| --- | --- |
| **Solo with a review** | The lead plans and builds. A reviewer checks the change. |
| **Quick fix** | The lead plans, a developer builds and a reviewer checks the change. |
| **Ship with checks** | A developer builds. Reviewers check the plan and the change, with an extra check for infrastructure work. |

## Follow the work

Open the line above the composer to see the plan, who is working and
which approvals remain. When a reviewer reaches the limit, open the
approval and choose **Another round** to keep reviewing. Choose **Waive**
to proceed without that approval and give a reason.

See [the run in the window](reference/teams.md#in-the-window) for what
happens when you switch teams or an approval expires.

## Setting up a team

Open **Settings** › **Agents** and choose **New team**. When the list
is empty, choose a starter or **Blank team**.

1. Choose who leads, plans and builds.
2. Add **Approval of the plan** under **Plan** or **Approval of the change**
   under **Build**. To review only certain paths, use **Only when it touches**.
3. Set **Review rounds** and choose **Save**.

See [team settings](reference/settings.md#teams) for the available roles
and [the team reference](reference/teams.md) for how approvals work.
