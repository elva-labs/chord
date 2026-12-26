import { contents, dataUrl, relativeImage, type Files, type Presented } from "./presentations";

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
  const paths = new Map<string, { bytes: number; digest?: string }>();
  const queue: string[] = [];
  const unavailable = new Set<string>();
  function miss(path = "") {
    unavailable.add(path);
    missing(true);
  }
  let active = 0, bytes = 0;
  function pump() {
    const { signal } = controller;
    while (!signal.aborted && active < 3 && queue.length) {
      const path = queue.shift()!;
      active++;
      void files.open(id, file, online, signal, copy => {
        const current = paths.get(path)!;
        if (signal.aborted || current.digest === copy.digest) return;
        const size = atob(copy.data).length;
        const total = bytes - current.bytes + size;
        if (total > 16 * 1024 * 1024) return miss(path);
        if (unavailable.delete(path)) missing(unavailable.size > 0);
        bytes = total;
        paths.set(path, { bytes: size, digest: copy.digest });
        send({ path, mime: copy.mime, value: copy.mime === "text/css" ? contents(copy) : dataUrl(copy) });
      }, false, path).finally(() => {
        if (!signal.aborted && !paths.get(path)?.digest) miss(path);
        active--;
        pump();
      }).catch(() => {});
    }
  }
  return {
    ask(url: string, sheet: string) {
      if (sheet && !paths.has(sheet)) return miss();
      const path = pagePath(url, sheet);
      if (!path || (!paths.has(path) && paths.size >= 64)) return miss();
      send({ url, sheet, resolved: path });
      if (paths.has(path)) return;
      paths.set(path, { bytes: 0 });
      queue.push(path);
      pump();
    },
    connect(connected: boolean) {
      if (online === connected) return;
      online = connected;
      controller.abort();
      controller = new AbortController();
      queue.length = 0;
      for (const [path, current] of paths) {
        if (online || !current.digest) queue.push(path);
      }
      pump();
    },
    stop: () => controller.abort(),
  };
}
