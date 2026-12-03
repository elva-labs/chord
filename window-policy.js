import { readFileSync } from "node:fs";

/**
 * The window's content security policy as `src-tauri/tauri.conf.json` has
 * it, written as a header's value.
 *
 * @returns {string}
 */
export function windowPolicy() {
  const conf = new URL("./src-tauri/tauri.conf.json", import.meta.url);
  /** @type {Record<string, string>} */
  const policy = JSON.parse(readFileSync(conf, "utf8")).app.security.csp;
  return Object.entries(policy)
    .map(([directive, sources]) => `${directive} ${sources}`)
    .join("; ");
}

/**
 * Sends the window's policy with everything the dev server answers: a
 * packaged app is given it by Tauri, while `tauri dev` and the browser
 * tests load the window from this server. A middleware, since
 * `server.headers` does not reach the pages SvelteKit renders.
 *
 * @returns {import("vite").Plugin}
 */
export function policyHeader() {
  return {
    name: "window-policy",
    configureServer(server) {
      const policy = windowPolicy();
      server.middlewares.use((_request, response, next) => {
        response.setHeader("Content-Security-Policy", policy);
        next();
      });
    },
  };
}
