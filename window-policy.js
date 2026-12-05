/** Where the app serves the files a presented page loads and the documents
    of its own frames: the scheme, and the address Windows takes it at. */
const FRAMES = /** @type {const} */ (["chord-page:", "http://chord-page.localhost"]);

/** Where the picture of the user's Chord account is, from GitHub. */
const PICTURES = /** @type {const} */ ("https://avatars.githubusercontent.com");

/**
 * The window's content security policy, as SvelteKit's `csp.directives`.
 * SvelteKit adds the hash of its own start script to `script-src`, sends
 * the policy as a header from the dev server and writes it into the built
 * page, so `tauri dev`, the browser tests and a packaged window run under
 * the same policy.
 *
 * @type {NonNullable<NonNullable<import("@sveltejs/kit").KitConfig["csp"]>["directives"]>}
 */
export const windowPolicy = {
  "default-src": ["self"],
  "script-src": ["self"],
  // Themes, the user's stylesheet, the editor and the app's components
  // all write styles into the page.
  "style-src": ["self", "unsafe-inline"],
  "img-src": ["self", "data:", "blob:", ...FRAMES, PICTURES],
  "media-src": ["self", "data:", "blob:", ...FRAMES],
  "font-src": ["self", "data:"],
  // Tauri's calls to the core, by its scheme and by the address Windows
  // takes it at.
  "connect-src": ["self", "ipc:", "http://ipc.localhost"],
  "frame-src": [...FRAMES],
  "worker-src": ["self"],
  // A PDF the viewer shows, embedded from its bytes.
  "object-src": ["data:"],
  "base-uri": ["self"],
  "form-action": ["none"],
};
