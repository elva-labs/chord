import type { Core, SessionLoginRequest, SessionLogin } from "$lib/core";

const kept = new Map<string, SessionLogin>();
let requests = 0;

/** Login commands shared by the unit cores that do not model a filesystem. */
export function withLoginCore<T extends object>(given: T): T & Pick<Core, "sessionLogin" | "sessionLoginsCapture" | "sessionStoreGet" | "cloneHome" | "cloneAvailable" | "cloneKnown" | "cloneParse" | "cloneCheck" | "cloneTrust" | "cloneTarget" | "cloneStart" | "cloneJobs" | "cloneCancel" | "clonePublicKey" | "cloneMakeKey" | "onCloneProgress" | "machineLists" | "onMachineListsChanged" | "onPhoneProject"> {
  return {
    machineLists: async () => ({ seq: 0, known: true, machines: [] }),
    onMachineListsChanged: async () => () => {},
    cloneHome: async () => "/home/user",
    cloneAvailable: async () => ({ supported: true, version: null }),
    cloneKnown: async () => [],
    cloneParse: async () => { throw new Error("Cloning is unavailable"); },
    cloneCheck: async () => ({ state: "noGit" as const }),
    cloneTrust: async () => { throw new Error("Cloning is unavailable"); },
    cloneTarget: async () => "absent" as const,
    cloneStart: async () => { throw new Error("Cloning is unavailable"); },
    cloneJobs: async () => [],
    cloneCancel: async () => { throw new Error("Cloning is unavailable"); },
    clonePublicKey: async () => null,
    cloneMakeKey: async () => { throw new Error("Cloning is unavailable"); },
    onCloneProgress: async () => () => {},
    async sessionLogin(project: string, request: SessionLoginRequest) {
      requests += 1;
      const directory = request.directory ?? null;
      const login: SessionLogin = { harness: request.harness, directory, folder: directory ?? "", defaultFolder: "", account: request.account ?? null };
      const key = request.id ? `${project}:${request.harness}:${request.id}` : request.token ? `${project}:token:${request.token}` : null;
      if (key === null) return login;
      if (!kept.has(key)) kept.set(key, login);
      return kept.get(key)!;
    },
    async sessionLoginsCapture() {},
    async onPhoneProject() { return () => {}; },
    ...given,
    async sessionStoreGet(project: string) {
      const answer = await (given as Partial<Core>).sessionStoreGet?.(project);
      return answer ?? { stored: false, data: { mine: {}, names: {}, ownNames: [], placeholderNames: [], tokens: {} } };
    },
  };
}

export function resetFakeLogins() { kept.clear(); requests = 0; }

export function fakeLoginCount() { return kept.size; }

export function fakeLoginRequestCount() { return requests; }
