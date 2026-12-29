import { core, type MachineList } from "$lib/core";
import { agentByKey, loadInstalled } from "$lib/agents.svelte";
import { agentOfRow, pickAgent } from "$lib/sessionAgents.svelte";
import { close, create, byKey, sessions, type Session } from "$lib/sessions.svelte";
import { accountThere } from "$lib/accountThere";
import { noWider } from "$lib/modeFit";
import { turnedByHand } from "$lib/readsOnly.svelte";
import { cancelTransfer, emptyDraft, startingThere, transfers } from "$lib/draftTransfer.svelte";
import { thisKind } from "$lib/hosting.svelte";
import { bringUnsent, readsOnlyNext, linkFor, linkOf, startAgain, stopForSwitch, unspoken } from "$lib/integrated.svelte";
import { goTo } from "$lib/workspace.svelte";
import { isOrchestratorFolder } from "$lib/orchestratorFolder.svelte";
import { isChatsFolder } from "$lib/chats.svelte";
import { unhost } from "$lib/elsewhere.svelte";
import { hostOf, pathOn } from "$lib/remotePath";
import { harnessLabel, installed } from "$lib/harness.svelte";
import { focusPane } from "$lib/layout.svelte";
import { hostFor, machineStatus } from "$lib/machineGroups";
import { machineLabel, revealMachine } from "$lib/machineView.svelte";
import { checkouts, cloneHint, confirmedProject, identityOf, notice, prepareProject, preparations, projectAt } from "$lib/sessionProject.svelte";
import { diagnostic } from "$lib/cloneJobs.svelte";

export function canPick(session: Session) {
  const remembered = session.kind === "integrated" && emptyDraft(session.token) &&
    !linkOf(session.key)?.conversation.order.length;
  return (unspoken(session) || remembered) && !session.workflow && !session.team && !session.following &&
    !session.startIn && !isOrchestratorFolder(session.project) && !isChatsFolder(session.project);
}

export function option(session: Session, machine?: MachineList) {
  const host = machine ? hostFor(machine) : null;
  const current = hostOf(session.project) === host;
  const identity = identityOf(session.project);
  const why = current ? "" : machine && machine.state !== "online"
    ? machine.state === "update" ? "Needs a newer Chord" : machineStatus(machine, Date.now())
    : !identity ? "This project has no git remote" : "";
  const paths = identity ? checkouts(identity, host) : [];
  const hint = !current && !why && identity && !paths.length ? cloneHint(identity) : "";
  const detail = paths.length > 1 ? pathOn(current ? session.project : paths[0]) : "";
  return { current, why, hint, detail };
}

export async function checkStart(session: Session, machine?: MachineList) {
  const { current, why, hint } = option(session, machine);
  if (current || why) return why;
  const identity = identityOf(session.project);
  let found: boolean;
  if (machine) {
    const { host } = await core().relayOpen(machine.device);
    if (host !== hostFor(machine)) return "The machine changed. Pick it again.";
    if (hint && identity && !(await core().cloneAvailable(host)).supported &&
      !(await confirmedProject(identity, machine)))
      return "This project is not on this machine and it cannot clone it";
    const report = await core().setupChecks(false, host + "/");
    found = report.checks.some(c => c.agent && c.id === session.agent && c.path !== null);
  } else found = installed().includes(session.agent);
  const where = machine ? "there" : "here";
  if (!found) return `${harnessLabel(session.agent)} is not installed ${where}`;
  const picked = agentOfRow(session.key, session.id);
  const path = identity && projectAt(identity, machine ? hostFor(machine) : null);
  if (picked && path) {
    await loadInstalled(path);
    if (!agentByKey(picked.key, path)) return `${picked.title} is not installed ${where}`;
  }
  return "";
}

function readyOn(row: Session, signal: AbortSignal) {
  const link = linkFor(row.key);
  let cleanup = () => {};
  return new Promise<void>((resolve, reject) => {
    const cancel = () => reject(new Error("Cancelled"));
    const stop = $effect.root(() => {
      $effect(() => {
        if (!byKey(row.key) || link.untrusted || !["starting", "running"].includes(row.status))
          reject(new Error(row.error || "The agent could not start on that machine."));
        else if (link.handle && link.conversation.ready) resolve();
      });
    });
    signal.addEventListener("abort", cancel, { once: true });
    cleanup = () => {
      stop();
      signal.removeEventListener("abort", cancel);
    };
  }).finally(() => cleanup());
}

export async function chooseStart(session: Session, machine?: MachineList) {
  const { token, key, agent } = session;
  const identity = identityOf(session.project);
  if (!identity || !canPick(session) || transfers[key] || option(session, machine).current) return;
  const name = machine ? machineLabel(machine) : "This " + thisKind();
  const abort = new AbortController();
  transfers[key] = { name, abort, send: false };
  const cancel = () => cancelTransfer(key);
  const changing = () => preparations[token] = { text: `Starting on ${name}…`, cancel };
  changing();
  abort.signal.addEventListener("abort", () => delete preparations[token], { once: true });
  const valid = () => !abort.signal.aborted && byKey(key) === session && canPick(session) && session.agent === agent;
  let staged: Session | undefined;
  try {
    const why = await checkStart(session, machine);
    if (!valid()) return;
    if (why) throw new Error(why);
    const path = await prepareProject(token, identity, machine, abort);
    if (!path || !valid()) return;
    changing();
    const picked = agentOfRow(key, session.id);
    if (picked) await loadInstalled(path);
    const account = await accountThere(path, agent, session.account, session.accountNamed);
    if (!valid()) return;
    if ("refusal" in account) throw new Error(account.refusal);
    const there = agentByKey(picked?.key, path);
    if (picked && !there) throw new Error(`${picked.title} is not installed there.`);
    const old = linkFor(key);
    const { model, effort, mode, policy } = old.conversation.settings;
    const readsOnly = readsOnlyNext(session) ?? old.conversation.readsOnly;
    const front = sessions.active;
    const next = staged = create(path, null, agent, null, null, model ?? session.model, account.account, null, "integrated");
    startingThere[next.token] = true;
    sessions.active = front;
    next.accountNamed = session.accountNamed;
    next.profile = session.profile;
    const link = linkFor(next.key);
    link.fromMachine = { model: next.model, effort, mode };
    link.conversation.settings = { ...link.fromMachine, policy };
    if (there) pickAgent(next.key, null, there);
    turnedByHand(next.key, null, readsOnly, !!there);
    await readyOn(next, abort.signal);
    await link.settlingChoice;
    if (!valid()) return;
    const actual = link.conversation.settings;
    if (mode && actual.mode !== mode && (!actual.mode || !noWider(agent, actual.mode, mode)))
      throw new Error(`${name} cannot use ${mode} mode or a narrower mode.`);
    if (policy && actual.policy?.selected !== policy.selected)
      throw new Error(`${name} cannot use the chosen approval policy.`);
    if (readsOnly && !link.conversation.readsOnly) throw new Error(`${name} cannot start in Reads only.`);
    const changes = [account.instead];
    for (const [label, before, after] of [["Model", model, actual.model], ["Effort", effort, actual.effort], ["Mode", mode, actual.mode]]) {
      if (before && before !== after) changes.push(`${label} ${before} is unavailable. Using ${after ?? "the default"}.`);
    }
    if (old.handle) await stopForSwitch(key);
    if (byKey(key) !== session) return;
    if (abort.signal.aborted) {
      if (!old.handle) void startAgain(key);
      return;
    }
    const show = sessions.active === key;
    unhost(path);
    bringUnsent(next, session);
    link.sendOnArrival = transfers[key]?.send === true;
    if (changes.some(Boolean)) notice(next.token, changes.filter(Boolean).join(" "));
    delete startingThere[next.token];
    staged = undefined;
    delete transfers[key];
    delete preparations[token];
    emptyDraft(token, false);
    close(key);
    if (show) {
      revealMachine(path);
      goTo(next.key);
      focusPane("agent");
    }
  } catch (error) {
    if (valid()) notice(token, diagnostic(error));
  } finally {
    if (staged) {
      emptyDraft(staged.token, false);
      delete startingThere[staged.token];
      close(staged.key);
    }
    if (transfers[key]?.abort === abort) {
      delete transfers[key];
      if (preparations[token]?.cancel === cancel) delete preparations[token];
    }
  }
}
