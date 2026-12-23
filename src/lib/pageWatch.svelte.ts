import { untrack } from "svelte";
import { core } from "$lib/core";
import { serveFrame } from "$lib/pageFrame";

type App = { owner: string; token: string; server: string; name?: string };
type Frame = { page: string } | App;

/** Registration order is the order in which the window lets frames run.
    A later event in any of them can block the same event loop. */
const live = new Map<symbol, Frame>();
const stopped = $state<Frame[]>([]);
let documentId = "";
let revision = 0;
let timer: ReturnType<typeof setInterval> | undefined;
let observe: (() => void) | undefined;
let attachments = () => "[]";
let capture = () => "{}";

export async function beginWatch(snapshot: () => string, images = () => "[]"): Promise<string | null> {
  const [id, recovery] = await core().pageRecovery();
  documentId = id;
  capture = snapshot;
  attachments = images;
  stopped.splice(0, stopped.length);
  if (!recovery) return null;
  const [frames, saved, imagesJSON] = recovery;
  for (const frame of new Set(frames)) stopped.push(JSON.parse(frame));
  if (!imagesJSON || imagesJSON === "[]") return saved;
  const restoredImages = new Map<string, unknown>(JSON.parse(imagesJSON));
  const copy = JSON.parse(saved);
  for (const [token, compose] of copy.drafts) compose.images = restoredImages.get(token) ?? [];
  return JSON.stringify(copy);
}

export function stoppedPage(page: string) {
  return stopped.some((frame) => "page" in frame && frame.page === page);
}

export function stoppedApps(owner: string | null) {
  return stopped.filter((frame): frame is App => "owner" in frame && frame.owner === owner);
}

function publish(snapshot: string, images?: string) {
  // A second stop must also leave the other previously stopped frames
  // alone. The most recently registered live frame comes last.
  const frames = live.size ? untrack(() => [...stopped, ...live.values()]) : [];
  return core().pageWatch(documentId, ++revision, frames.map(frame => JSON.stringify(frame)), snapshot, images);
}

function changed() {
  observe?.();
  observe = undefined;
  if (!live.size) {
    clearInterval(timer);
    timer = undefined;
    return publish("");
  }
  if (!timer) timer = setInterval(() => void core().pageBeat(documentId).catch(() => {}), 500);
  // Wait for the first copy before exposing the frame. Later changes,
  // including the last keystroke before a hang, go over immediately.
  let registered!: Promise<void>;
  observe = $effect.root(() => {
    // Image bytes have their own dependencies. Typing updates the small
    // snapshot immediately without reading or transferring base64 again.
    const images = $derived.by(attachments);
    let previousImages = untrack(() => images);
    let previous = untrack(capture);
    registered = publish(previous, previousImages);
    $effect(() => {
      const current = capture();
      const changed = images !== previousImages;
      if (current === previous && !changed) return;
      previous = current;
      previousImages = images;
      void publish(current, changed ? images : undefined).catch(() => {});
    });
  });
  return registered;
}

export function watchFrame(frame: Frame, ready: () => void, failed: () => void) {
  const key = Symbol();
  live.set(key, frame);
  void changed().then(
    () => { if (live.has(key)) ready(); },
    () => { if (live.has(key)) failed(); },
  );
  return () => {
    if (live.delete(key)) void changed().catch(() => {});
  };
}

/** A frame starts only when its address is ready and Rust has a copy of
    the window. A replacement address for an evicted document keeps the
    same registration. */
export function serveWatchedFrame(
  frame: Frame,
  html: string,
  use: (address: string) => void,
  failed: () => void,
  drawing?: string,
) {
  let stop: (() => void) | undefined;
  let ready = false;
  let address = "";
  const fail = () => {
    stop?.();
    failed();
  };
  const release = serveFrame(html, given => {
    address = given;
    if (ready) use(address);
    else stop ??= watchFrame(frame, () => {
      ready = true;
      use(address);
    }, fail);
  }, fail, drawing);
  return () => {
    release();
    stop?.();
  };
}
