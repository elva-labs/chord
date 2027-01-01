import { contents, dataUrl, relativeImage, Stalled, type Files, type Presented, type ResourceRead } from "./presentations";

// Resolve a sheet's own references before sending a decoded name to
// the host. A parent step can consume only a folder already entered.
export function pagePath(url: string, sheet = "") {
  const parts = sheet.split("/").slice(0, -1);
  if (!url || url.startsWith("/")) return null;
  for (const part of url.split(/[?#]/, 1)[0].split("/")) {
    if (part === ".") continue;
    if (part === "..") {
      if (!parts.pop()) return null;
    } else {
      const name = relativeImage(part);
      if (!name || name.includes("/")) return null;
      parts.push(name);
    }
  }
  const path = parts.join("/");
  return new TextEncoder().encode(path).length <= 1024 && path || null;
}

export function pageAssets(files: Files, id: string, file: Presented, online: boolean,
  send: (value: object) => void, missing: (any: boolean) => void) {
  let controller = new AbortController();
  const paths = new Map<string, { bytes: number; digest?: string; read: ResourceRead; retries: number }>();
  const queue: string[] = [];
  const unavailable = new Set<string>();
  function miss(path = "") {
    if (path && !paths.get(path)?.digest) send({ path, failed: true });
    unavailable.add(path);
    missing(true);
  }
  const retrying = new Set<ReturnType<typeof setTimeout>>();
  function stop() {
    controller.abort();
    for (const timer of retrying) clearTimeout(timer);
    retrying.clear();
  }
  let active = 0, bytes = 0;
  function pump() {
    const { signal } = controller;
    while (!signal.aborted && active < 3 && queue.length) {
      const path = queue.shift()!;
      const current = paths.get(path)!;
      active++;
      void files.open(id, file, online, signal, copy => {
        if (signal.aborted || current.digest === copy.digest) return;
        const size = atob(copy.data).length;
        const total = bytes - current.bytes + size;
        if (total > 16 * 1024 * 1024) return miss(path);
        if (unavailable.delete(path)) missing(unavailable.size > 0);
        bytes = total;
        current.bytes = size;
        current.digest = copy.digest;
        send({ path, mime: copy.mime, value: copy.mime === "text/css" ? contents(copy) : dataUrl(copy) });
      }, false, path, current.retries > 0, current.read).then(() => {
        if (signal.aborted || !online) return;
        current.retries = 0;
        if (current.read.prefix) queue.push(path);
      }, error => {
        if (signal.aborted || !online) return;
        // A brief transport loss need not change the session's online flag.
        const transient = error instanceof Stalled || error?.message === "This transfer expired. Open the file again." ||
          error?.message === "This file changed while being read. Open it again." ||
          (error?.message && !error.refused && !(error instanceof Error));
        if (transient) {
          const timer = setTimeout(() => {
            retrying.delete(timer);
            if (signal.aborted) return;
            queue.push(path);
            pump();
          }, Math.min(8000, 500 * 2 ** current.retries++));
          retrying.add(timer);
        } else {
          current.read.prefix = undefined;
          if (!current.digest) miss(path);
        }
      }).finally(() => {
        active--;
        pump();
      });
    }
  }
  return {
    ask(url: string, sheet: string) {
      const path = (!sheet || paths.has(sheet)) && pagePath(url, sheet);
      if (!path || (!paths.has(path) && paths.size >= 64)) {
        send({ url, sheet, failed: true });
        return miss();
      }
      send({ url, sheet, resolved: path });
      if (paths.has(path)) return;
      paths.set(path, { bytes: 0, retries: 0, read: { yieldToOthers: () => active > 1 || queue.length > 0 } });
      queue.push(path);
      pump();
    },
    connect(connected: boolean) {
      if (online === connected) return;
      online = connected;
      stop();
      controller = new AbortController();
      queue.length = 0;
      const paused = [];
      for (const [path, current] of paths) {
        if (!online && current.digest) continue;
        if (current.read.prefix) paused.push(path);
        else queue.push(path);
      }
      queue.push(...paused);
      pump();
    },
    stop,
  };
}
