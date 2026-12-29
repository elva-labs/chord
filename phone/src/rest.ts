import { SETTLE } from "$lib/components/AskChoices.svelte";

let timer: ReturnType<typeof setTimeout> | undefined;

/** Takes no taps for a moment, as something else has come up under the
    finger: the second tap of a double tap was meant for what stood there.
    app.css holds what each kind covers. After an answer the top bar still
    takes taps, as nothing of it has moved. */
export function restTaps(after: "answer" | "page" | "lock") {
  const { dataset } = document.documentElement;
  if (after !== "answer" || !dataset.rest) dataset.rest = after;
  clearTimeout(timer);
  timer = setTimeout(() => { delete dataset.rest; }, SETTLE);
}
