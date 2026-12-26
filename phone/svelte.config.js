import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";
import { warningFilter } from "../svelte-warnings.js";

export default {
  preprocess: vitePreprocess(),
  compilerOptions: { warningFilter },
};
