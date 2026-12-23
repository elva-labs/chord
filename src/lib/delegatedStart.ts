import { hostOf } from "$lib/remotePath";
import { isUntrusted, type IntegratedTrustOptions } from "$lib/core";

/** Only launches currently owned by a conductor call can put a trust
    question to its caller. The launch keeps its original options. */
export const delegated = new Map<string, (target: IntegratedTrustOptions) => Promise<void>>();

/** The host names the live run in its namespace. Keep the handle separate
    from the message a failed attachment shows. */
export class LiveRun extends Error {
  readonly handle: string;
  readonly terminal: boolean;

  constructor(project: string, id: string) {
    super(id.startsWith("pty-")
      ? "The terminal is already running. Try opening it again."
      : "This session is running as a conversation. Try opening it again.");
    this.terminal = id.startsWith("pty-");
    const host = hostOf(project);
    this.handle = host === null ? id : host + "#" + id;
  }
}

/** Stop returns before the terminal exits. A new start can reach the
    host while the old process still owns the token. */
const stopping = new Map<string, { token: string; exited: Promise<void>; finish: () => void }>();

export function stoppingTerminal(id: string, token: string) {
  stoppedTerminal(id);
  let finish!: () => void;
  const exited = new Promise<void>((resolve) => {
    const timer = setTimeout(() => stoppedTerminal(id), 2000);
    finish = () => {
      clearTimeout(timer);
      resolve();
    };
  });
  stopping.set(id, { token, exited, finish });
}

export function stoppedTerminal(id: string) {
  stopping.get(id)?.finish();
  stopping.delete(id);
}

export async function launchWithTrust<T extends IntegratedTrustOptions & { token?: string }, R>(
  key: string,
  options: T,
  launch: (options: T) => Promise<R>,
): Promise<R> {
  const ask = delegated.get(key);
  // Keep the exit even if its event arrives before the refusal.
  const ending = [...stopping].find(([, run]) => run.token === options.token);
  const start = async (retry = true): Promise<R> => {
    try {
      return await launch(options);
    } catch (error) {
      const text = error instanceof Error ? error.message : String(error);
      const live = /session already running: ((?:int|pty)-\d+)$/.exec(text);
      if (live) {
        const run = new LiveRun(options.project, live[1]);
        if (run.handle !== ending?.[0]) throw run;
        if (!retry) throw new Error("The terminal is still stopping. Try again in a moment.");
        // The end may have gone unheard. Ask the host once more even
        // when the wait expired, never attaching to the run we stopped.
        await ending[1].exited;
        return start(false);
      }
      if (text.includes("session already running:")) throw new Error("This session is already running.");
      if (text.includes("being started again on another device"))
        throw new Error("This session is being started again on another device. Try again in a moment.");
      throw error;
    }
  };
  try {
    return await start();
  } catch (error) {
    if (!ask || !isUntrusted(error) || delegated.get(key) !== ask) throw error;
    const { agent, project, cwd, configDir } = options;
    await ask({ agent, project, cwd, configDir });
    return start();
  }
}
