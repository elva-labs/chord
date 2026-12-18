import { harnessDescriptor } from "$lib/harness.svelte";
import { core, type HarnessId, type SessionLogin } from "$lib/core";
import { accounts, dirFor, names } from "$lib/accounts.svelte";
import { hostOf } from "$lib/remotePath";

interface Row {
  project: string;
  agent: HarnessId;
  account: string | null;
  id?: string | null;
  token?: string;
  login?: SessionLogin;
  directory?: string;
}

const kept = $state<Record<string, Record<string, SessionLogin>>>({});
const resolved = $state<Record<string, SessionLogin>>({});
const machine = (project: string) => hostOf(project) ?? "local";
const choiceKey = (project: string, agent: HarnessId, account: string | null) =>
  JSON.stringify([machine(project), agent, dirFor(account, agent) ?? ""]);

export function savedLogin(row: Row): SessionLogin | undefined {
  const table = kept[machine(row.project)] ?? {};
  return row.login ?? (row.id ? table[`${row.agent}:${row.id}`] : undefined) ??
    (row.token ? table[`token:${row.token}`] : undefined);
}

export function sessionDir(row: Row): string | undefined {
  return savedLogin(row)?.directory || dirFor(row.account, row.agent);
}

export async function captureLogin(row: Row, resume = false): Promise<SessionLogin> {
  const login = await core().sessionLogin(row.project, {
    harness: row.agent, id: row.id, token: row.token,
    directory: savedLogin(row)?.directory ?? row.directory ?? dirFor(row.account, row.agent),
    account: row.account, resume,
  });
  row.login = login;
  const table = kept[machine(row.project)] ??= {};
  if (row.id) table[`${row.agent}:${row.id}`] = login;
  if (row.token) table[`token:${row.token}`] = login;
  return login;
}

export async function readLoginStore(project: string): Promise<void> {
  const stored = await core().sessionStoreGet(project);
  if (stored.unreadable) throw new Error("The session logins cannot be read.");
  kept[machine(project)] = stored.data.sessionLogins ?? {};
}

export function retainedLoginSources(project: string): SessionLogin[] {
  return [...new Map(Object.values(kept[machine(project)] ?? {}).map(login => [`${login.harness}:${login.folder}`, login])).values()];
}

export async function resolveChoices(project: string, agent: HarnessId): Promise<void> {
  await Promise.all([null, ...names()].map(async account => {
    const key = choiceKey(project, agent, account);
    if (resolved[key]) return;
    resolved[key] = await core().sessionLogin(project, { harness: agent, directory: dirFor(account, agent), account });
  }));
}

export function loginForChoice(project: string, agent: HarnessId, account: string | null): SessionLogin | undefined {
  return resolved[choiceKey(project, agent, account)];
}

export function loginAccounts(project: string, agent: HarnessId, login: SessionLogin): (string | null)[] {
  return [null, ...names()].filter(account => {
    if (account !== null && harnessDescriptor(agent)?.dirVar !== "" && !Object.hasOwn(accounts.list[account] ?? {}, agent)) return false;
    const candidate = loginForChoice(project, agent, account);
    return candidate?.folder === login.folder;
  });
}

export function loginLabel(row: Row): string {
  const login = savedLogin(row) ?? loginForChoice(row.project, row.agent, row.account);
  if (!login) {
    const directory = dirFor(row.account, row.agent);
    if (!directory) return "Default";
    return names().find(name => dirFor(name, row.agent) === directory) ?? directory;
  }
  if (login.folder === login.defaultFolder) return "Default";
  return loginAccounts(row.project, row.agent, login)[0] ?? login.folder;
}

export function resetLogins() {
  for (const key of Object.keys(kept)) delete kept[key];
  for (const key of Object.keys(resolved)) delete resolved[key];
}

export function folderForAccount(host: string | null, agent: HarnessId, account: string | null): string {
  if (account !== null && harnessDescriptor(agent)?.dirVar !== "" && !Object.hasOwn(accounts.list[account] ?? {}, agent)) return `unknown:${account}`;
  const key = JSON.stringify([host ?? "local", agent, dirFor(account, agent) ?? ""]);
  return resolved[key]?.folder ?? dirFor(account, agent) ?? "";
}

/** Both the session and the proposed start resolve on the same machine. */
export function sharesLogin(row: Row, project: string, agent: HarnessId, account: string | null): boolean {
  if (row.agent !== agent || machine(row.project) !== machine(project)) return false;
  const source = savedLogin(row)?.folder ?? folderForAccount(hostOf(row.project), row.agent, row.account);
  return source === folderForAccount(hostOf(project), agent, account);
}

export function loginForDirectory(project: string, agent: HarnessId, directory: string): SessionLogin | undefined {
  return resolved[JSON.stringify([machine(project), agent, directory])];
}

export async function resolveDirectory(project: string, agent: HarnessId, directory: string): Promise<void> {
  const key = JSON.stringify([machine(project), agent, directory]);
  if (!resolved[key]) resolved[key] = await core().sessionLogin(project, { harness: agent, directory: directory || undefined });
}
