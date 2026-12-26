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
  send: (value: object) => void, miss: () => void) {
  const controller = new AbortController();
  const { signal } = controller;
  const paths = new Map<string, number>();
  const queue: string[] = [];
  let active = 0, bytes = 0;
  function pump() {
    while (!signal.aborted && active < 3 && queue.length) {
      const path = queue.shift()!;
      active++;
      void files.open(id, file, online, signal, copy => {
        const size = atob(copy.data).length;
        const total = bytes - paths.get(path)! + size;
        if (total > 16 * 1024 * 1024) return miss();
        bytes = total;
        paths.set(path, size);
        send({ path, mime: copy.mime, value: copy.mime === "text/css" ? contents(copy) : dataUrl(copy) });
      }, false, path).finally(() => {
        if (!signal.aborted && !paths.get(path)) miss();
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
      paths.set(path, 0);
      queue.push(path);
      pump();
    },
    stop: () => controller.abort(),
  };
}
