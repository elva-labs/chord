/**
 * Where the app serves the files a presented page loads and the documents
 * of its own frames, as the platform the app is built for takes the
 * scheme: the scheme itself, or the address Windows takes it at. Tauri
 * names the platform while it builds or serves the window; the browser
 * tests and a page built without it get both.
 *
 * @param {string | undefined} platform
 * @returns {NonNullable<NonNullable<import("@sveltejs/kit/vite").Config["csp"]>["directives"]>["frame-src"] & {}}
 */
export function framesFor(platform) {
  if (platform === "windows" || platform === "android") return ["http://chord-page.localhost"];
  if (platform) return ["chord-page:"];
  return ["chord-page:", "http://chord-page.localhost"];
}

const FRAMES = framesFor(process.env.TAURI_ENV_PLATFORM);

/** Where the picture of the user's Chord account is, from GitHub. */
const PICTURES = /** @type {const} */ ("https://avatars.githubusercontent.com");

/**
 * The window's content security policy, as SvelteKit's `csp.directives`.
 * SvelteKit adds the hash of its own start script to `script-src`, sends
 * the policy as a header from the dev server and writes it into the built
 * page, so `tauri dev`, the browser tests and a packaged window run under
 * the same policy.
 *
 * @type {NonNullable<NonNullable<import("@sveltejs/kit/vite").Config["csp"]>["directives"]>}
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
  // takes it at, and blobs the window made itself, which WebKit's PDF
  // viewer reads an embedded PDF through.
  "connect-src": ["self", "ipc:", "http://ipc.localhost", "blob:"],
  "frame-src": [...FRAMES],
  "worker-src": ["self"],
  // A PDF the viewer shows, embedded from a blob of its bytes.
  "object-src": ["blob:"],
  "base-uri": ["self"],
  "form-action": ["none"],
};
