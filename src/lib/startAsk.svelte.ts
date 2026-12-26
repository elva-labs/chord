/**
 * Whether the user is asked before every session another session starts.
 *
 * Off, a start in the starter's own project, on its agent and account,
 * goes ahead without a question where the starter's mode is known, the
 * session beginning in no more than that mode, and only the rest are put
 * to the user. On, every start is. It is a setting kept with the others
 * for the machine, off unless the user turns it on, and the user's alone
 * to change.
 */

import type { Settings, StartAnswer, StartEdit } from "$lib/core";
import { persist } from "$lib/persist";

export const startAsk = $state({
  /** Whether every start is put to the user. */
  every: false,
  answers: [] as StartAnswer[],
});

/** This part of the settings. */
export function startAskSettings(): Pick<Settings, "askEveryStart" | "startAnswers"> {
  return {
    askEveryStart: startAsk.every,
    ...(startAsk.answers.length ? { startAnswers: $state.snapshot(startAsk.answers) } : {}),
  };
}

/** Takes the core's word for the machine. Anything but true is off. */
export function adoptStartAsk(value: unknown, answers: StartAnswer[] = []) {
  startAsk.answers = answers;
  startAsk.every = value === true;
}

/** Sets whether every start is put to the user, from the next one. */
export function setAskEveryStart(on: boolean) {
  startAsk.every = on;
  persist({ askEveryStart: on });
}

export function sameAnswer(a: StartAnswer, b: StartAnswer): boolean {
  return a.from === b.from && a.to === b.to && a.account === b.account && a.bare === b.bare;
}

export function editStarts(edit: StartEdit) {
  if ("allow" in edit) {
    if (startAsk.answers.some(a => sameAnswer(a, edit.allow.answer))) return;
    startAsk.answers.push(edit.allow.answer);
  } else {
    const kept = startAsk.answers.filter(a => {
      if ("remove" in edit) return !sameAnswer(a, edit.remove);
      if ("forget" in edit) return a.from !== edit.forget && a.to !== edit.forget;
      return a.from !== edit.revoke.from || a.to !== edit.revoke.to;
    });
    if (kept.length === startAsk.answers.length) return;
    startAsk.answers = kept;
  }
  void persist({ startEdit: $state.snapshot(edit) });
}

/** Test seam. */
export function resetStartAsk() {
  startAsk.every = false;
  startAsk.answers = [];
}
