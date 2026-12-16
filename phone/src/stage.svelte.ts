import type { Phone, Stage } from "./phone";

/** The account service this build talks to, once the app has said. */
export const account = $state<{ stage: Stage | null }>({ stage: null });

export async function loadStage(phone: Phone): Promise<void> {
  try {
    account.stage = await phone.stage();
  } catch {
    account.stage = null;
  }
}

/** The words a build that does not talk to production shows, or null for
    one that does and while the app has not said. */
export function stageWords(stage: Stage | null): string | null {
  if (stage === null || stage.production) return null;
  return stage.issuer === null ? "Development build, no account service" : "Development build";
}
