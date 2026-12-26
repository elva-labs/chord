import { core, type MachineList } from "$lib/core";
import { agentByKey, loadInstalled } from "$lib/agents.svelte";
import { agentOfRow, pickAgent } from "$lib/sessionAgents.svelte";
import { close, create, byKey, sessions, type Session } from "$lib/sessions.svelte";
import { moveDrafts } from "$lib/continuing.svelte";
import { linkFor, linkOf, stopForSwitch, unspoken } from "$lib/integrated.svelte";
import { goTo } from "$lib/workspace.svelte";
import { isOrchestratorFolder } from "$lib/orchestratorFolder.svelte";
import { isChatsFolder } from "$lib/chats.svelte";
import { unhost } from "$lib/elsewhere.svelte";
import { hostOf } from "$lib/remotePath";
import { harnessLabel, installed } from "$lib/harness.svelte";
import { focusPane } from "$lib/layout.svelte";
import { hostFor, machineStatus } from "$lib/machineGroups";
import { revealMachine } from "$lib/machineView.svelte";
import { cloneHint, identityOf, notice, prepareProject, preparations, projectAt } from "$lib/sessionProject.svelte";
import { diagnostic } from "$lib/cloneJobs.svelte";

export function canPick(session: Session) {
  return unspoken(session) && !session.workflow && !session.team && !session.following &&
    !session.startIn && !isOrchestratorFolder(session.project) && !isChatsFolder(session.project);
}

export function option(session: Session, machine?: MachineList) {
  const host = machine ? hostFor(machine) : null;
  const current = hostOf(session.project) === host;
  const identity = identityOf(session.project);
  const why = current ? "" : machine && machine.state !== "online"
    ? machine.state === "update" ? "Needs a newer Chord" : machineStatus(machine, Date.now())
    : !identity ? "This project has no git remote" : "";
  const hint = !current && !why && identity && !projectAt(identity, host) ? cloneHint(identity) : "";
  return { current, why, hint };
}

export async function checkStart(session: Session, machine?: MachineList) {
  const { current, why, hint } = option(session, machine);
  if (current || why) return why;
  let found: boolean;
  if (machine) {
    const { host } = await core().relayOpen(machine.device);
    if (host !== hostFor(machine)) return "The machine changed. Pick it again.";
    if (hint) {
      const reply = await core().sessionTakeIn(host, { token: session.token });
      if (reply.state === "server") return "A server cannot take sessions yet";
      if (reply.state !== "checks" || !(await core().cloneAvailable(host)).supported) return "Needs a newer Chord";
    }
    const report = await core().setupChecks(false, host + "/");
    found = report.checks.some(c => c.agent && c.id === session.agent && c.path !== null);
  } else found = installed().includes(session.agent);
  const where = machine ? "there" : "here";
  if (!found) return `${harnessLabel(session.agent)} is not installed ${where}`;
  const picked = agentOfRow(session.key, session.id);
  const identity = identityOf(session.project);
  const path = identity && projectAt(identity, machine ? hostFor(machine) : null);
  if (picked && path) {
    await loadInstalled(path);
    if (!agentByKey(picked.key, path)) return `${picked.title} is not installed ${where}`;
  }
  return "";
}

const switching = new Set<string>();
export async function chooseStart(session: Session, machine?: MachineList) {
  const { token, key, agent } = session;
  const identity = identityOf(session.project);
  if (!identity || !canPick(session) || switching.has(key) || option(session, machine).current) return;
  switching.add(key);
  const valid = () => byKey(key) === session && canPick(session) && session.agent === agent;
  try {
    const why = await checkStart(session, machine);
    if (!valid()) return;
    if (why) throw new Error(why);
    const path = await prepareProject(token, identity, machine);
    if (!path || !valid()) return;
    const picked = agentOfRow(key, session.id);
    if (picked) await loadInstalled(path);
    if (!valid()) return;
    const there = agentByKey(picked?.key, path);
    if (picked && !there) throw new Error(`${picked.title} is not installed there.`);
    const old = linkOf(key);
    if (!old || old.busy || !old.handle) throw new Error("Wait for the agent to start, then pick the machine again.");
    const { model, effort, mode } = old.conversation.settings;
    notice(token, "Changing machine…");
    await stopForSwitch(key);
    if (byKey(key) !== session) return;
    const front = sessions.active;
    unhost(path);
    const next = create(path, null, agent, null, null, model ?? session.model, undefined, null, "integrated");
    const link = linkFor(next.key);
    link.fromMachine = { model: next.model, effort, mode };
    link.conversation.settings = { ...link.fromMachine };
    if (there) pickAgent(next.key, null, there);
    moveDrafts([key], next.key);
    delete preparations[token];
    close(key);
    if (front === key) {
      revealMachine(path);
      goTo(next.key);
      focusPane("agent");
    } else sessions.active = front;
  } catch (error) {
    if (byKey(key)) notice(token, diagnostic(error));
  } finally {
    switching.delete(key);
  }
}
