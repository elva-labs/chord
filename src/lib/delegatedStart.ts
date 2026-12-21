import { isUntrusted, type IntegratedTrustOptions } from "$lib/core";

/** Only launches currently owned by a conductor call can put a trust
    question to its caller. The launch keeps its original options. */
export const delegated = new Map<string, (target: IntegratedTrustOptions, reason: string) => Promise<void>>();

export async function launchWithTrust<T extends IntegratedTrustOptions, R>(
  key: string,
  options: T,
  launch: (options: T) => Promise<R>,
): Promise<R> {
  const ask = delegated.get(key);
  try {
    return await launch(options);
  } catch (error) {
    if (!ask || !isUntrusted(error) || delegated.get(key) !== ask) throw error;
    const { agent, project, cwd, configDir } = options;
    await ask({ agent, project, cwd, configDir }, error instanceof Error ? error.message : String(error));
    return launch(options);
  }
}
