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
  return [
    row.login,
    row.id ? table[`${row.agent}:${row.id}`] : undefined,
    row.token ? table[`token:${row.token}`] : undefined,
  ].find(login => login?.harness === row.agent);
}

/** The login a conversation ran with, where its harness is not known. */
export function loginOfConversation(project: string, id: string): SessionLogin | undefined {
  return Object.entries(kept[machine(project)] ?? {}).find(([key, login]) => key === `${login.harness}:${id}`)?.[1];
}

/** The core has replaced both saved keys on arrival. Earlier messages
    can be read before the first start refreshes the window's copy. */
export function arrivedLogin(row: Row) {
  keepLogin(row, loginForChoice(row.project, row.agent, row.account) ?? accountLogin(row.agent, row.account));
}

function keepLogin(row: Row, login: SessionLogin) {
  row.login = login;
  const table = kept[machine(row.project)] ??= {};
  if (row.id) table[`${row.agent}:${row.id}`] = login;
  if (row.token) table[`token:${row.token}`] = login;
  return login;
}

export function sessionDir(row: Row): string | undefined {
  const login = savedLogin(row);
  return login ? login.directory ?? undefined : row.directory ?? dirFor(row.account, row.agent);
}

/** Whether a session's folder is still to be asked of its machine. A
    session on another machine can run under an account this one does not
    have, and that machine keeps the login it ran with: `readLoginStore`
    reads it, and `sessionDir` then says the folder. */
export const loginUnread = (row: Row) => hostOf(row.project) !== null && savedLogin(row) === undefined;

/** Optional commands on another machine never hold local work open. */
async function requestLogin<T>(project: string, request: () => Promise<T>): Promise<T> {
  if (hostOf(project) === null) return request();
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      request(),
      new Promise<never>((_, reject) => {
        timer = setTimeout(() => reject(new Error("The machine did not answer the login request.")), 2000);
      }),
    ]);
  } finally {
    clearTimeout(timer);
  }
}

function accountLogin(agent: HarnessId, account: string | null): SessionLogin {
  const directory = dirFor(account, agent);
  return { harness: agent, directory: directory ?? null, folder: directory ?? "", defaultFolder: "", account };
}

export async function captureLogin(row: Row, resume = false): Promise<SessionLogin> {
  let login: SessionLogin;
  try {
    login = await requestLogin(row.project, () => core().sessionLogin(row.project, {
      harness: row.agent, id: row.id, token: row.token,
      directory: sessionDir(row), account: row.account, resume,
    }));
  } catch (error) {
    if (hostOf(row.project) === null || String(error).includes("Restore that folder")) throw error;
    delete kept[machine(row.project)];
    delete row.login;
    return accountLogin(row.agent, row.account);
  }
  return keepLogin(row, login);
}

export async function readLoginStore(project: string) {
  try {
    const stored = await requestLogin(project, () => core().sessionStoreGet(project));
    kept[machine(project)] = stored.unreadable ? {} : stored.data.sessionLogins ?? {};
  } catch {
    kept[machine(project)] = {};
  }
  // The host stores a login by token before a fresh conversation has an
  // id. Resumed conversations can also have a harness-qualified id key.
  const table = kept[machine(project)];
  const byId = new Map<string, SessionLogin | null>();
  for (const [key, login] of Object.entries(table)) {
    const separator = key.indexOf(":");
    if (separator < 0 || key.startsWith("token:")) continue;
    const id = key.slice(separator + 1);
    const matches = key.slice(0, separator) === login.harness;
    byId.set(id, matches && !byId.has(id) ? login : null);
  }
  return (id: string, token?: string, recorded?: HarnessId) => {
    const named = byId.get(id);
    const bound = token ? table[`token:${token}`] : undefined;
    if (named === null) return null;
    // A token survives a change of harness before a chat's first message.
    // Without a qualified id, its login needs independent confirmation.
    if (!named) return bound && bound.harness !== recorded ? null : bound;
    if (recorded && named.harness !== recorded) return null;
    if (bound && (named.harness !== bound.harness || named.folder !== bound.folder)) return null;
    return named;
  };
}

export async function captureMachineLogins(project: string, bundles: Record<string, import("$lib/core").AccountDirs>): Promise<void> {
  try {
    await requestLogin(project, () => core().sessionLoginsCapture(project, bundles));
  } catch (error) {
    if (hostOf(project) === null || String(error).includes("session store cannot be read")) throw error;
  }
}

export function retainedLoginSources(project: string): SessionLogin[] {
  return [...new Map(Object.values(kept[machine(project)] ?? {}).map(login => [`${login.harness}:${login.folder}`, login])).values()];
}

export async function resolveChoices(project: string, agent: HarnessId, refresh = false): Promise<void> {
  await Promise.all([null, ...names()].map(async account => {
    const key = choiceKey(project, agent, account);
    if (!refresh && resolved[key]) return;
    try {
      resolved[key] = await requestLogin(project, () => core().sessionLogin(project, { harness: agent, directory: dirFor(account, agent), account }));
    } catch (error) {
      delete resolved[key];
      // Another machine is asked again the next time, once it answers.
      if (hostOf(project) === null) throw error;
    }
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

export function loginCount(project: string, agent: HarnessId): number {
  const folders = new Set([folderForAccount(hostOf(project), agent, null)]);
  for (const account of names()) {
    if (harnessDescriptor(agent)?.dirVar === "" || Object.hasOwn(accounts.list[account], agent)) {
      folders.add(folderForAccount(hostOf(project), agent, account));
    }
  }
  for (const login of retainedLoginSources(project)) {
    if (login.harness === agent) folders.add(login.folder);
  }
  return folders.size;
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

export async function resolveDirectory(project: string, agent: HarnessId, directory: string, refresh = false): Promise<void> {
  const key = JSON.stringify([machine(project), agent, directory]);
  if (refresh || !resolved[key]) {
    try {
      resolved[key] = await requestLogin(project, () => core().sessionLogin(project, { harness: agent, directory: directory || undefined }));
    } catch (error) {
      delete resolved[key];
      if (hostOf(project) === null) throw error;
    }
  }
}
