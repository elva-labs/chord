import { vi } from "vitest";
import { NO_INSETS, type Insets, type Phone, type Stage } from "../../src/phone";

/** A phone whose insets the test moves and whose bars it reads. */
export function fakePhone(stage: Stage | Error = { issuer: "https://chord.elva.land/", production: true }) {
  let insets: Insets = NO_INSETS;
  const heard = new Set<(insets: Insets) => void>();
  const bars: boolean[] = [];
  const phone: Phone = {
    stage: vi.fn(async () => {
      if (stage instanceof Error) throw stage;
      return stage;
    }),
    insets: () => insets,
    onInsets(listener) {
      heard.add(listener);
      return () => heard.delete(listener);
    },
    systemBars: (dark) => void bars.push(dark),
  };
  return {
    phone,
    bars,
    listeners: () => heard.size,
    move(next: Insets) {
      insets = next;
      for (const listener of heard) listener(next);
    },
  };
}
