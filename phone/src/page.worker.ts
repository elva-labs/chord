import { newQuickJSWASMModuleFromVariant, newVariant } from "quickjs-emscripten-core";
import RELEASE_SYNC from "@jitl/quickjs-wasmfile-release-sync";
import wasm from "@jitl/quickjs-wasmfile-release-sync/wasm?url&inline";
import dom from "linkedom/worker?raw";
import runtime from "./pageRuntime.js?raw";

// The interpreter gets strings only. Even a forged snapshot goes through
// the same renderer as the original page. Never dump a guest object.
self.onmessage = async ({ data: { html, width, height } }) => {
  try {
    const wasmBinary = wasm.startsWith("data:")
      ? Uint8Array.from(atob(wasm.split(",")[1]), c => c.charCodeAt(0)).buffer
      : await (await fetch(wasm)).arrayBuffer();
    const engine = await newQuickJSWASMModuleFromVariant(newVariant(RELEASE_SYNC, {
      wasmBinary, wasmLocation: "quickjs.wasm",
    }));
    const vm = engine.newContext();
    vm.runtime.setMemoryLimit(32 * 1024 * 1024);
    vm.runtime.setMaxStackSize(512 * 1024);
    let deadline = 0;
    vm.runtime.setInterruptHandler(() => performance.now() > deadline);
    function run(code: string) {
      deadline = performance.now() + 750;
      const result = vm.evalCode(code);
      if (result.error) throw Error();
      const value = result.value;
      const output = vm.typeof(value) === "string" ? vm.getString(value) : "";
      value.dispose();
      if (vm.runtime.executePendingJobs(100).error) throw Error();
      if (output.length > 2_000_000) throw Error();
      return output;
    }
    // LinkeDOM's standalone bundle runs inside the guest, including
    // parsing and event dispatch. Adapt its ESM exports for a script.
    const library = dom.replace(/^export const /gm, "const ").replace(/^export \{.*$/gm, "");
    run(runtime + "\nconst pageDriver = start((()=>{" + library + "\nreturn parseHTML})()," +
      [JSON.stringify(html), width, height].join(",") + ");");
    function paint() {
      const snapshot = run("pageDriver.snapshot()");
      if (snapshot) postMessage({ snapshot });
    }
    paint();
    run("pageDriver.run()");
    paint();
    self.onmessage = ({ data }) => {
      try {
        run("pageDriver.event(..." + JSON.stringify(data) + ")");
        paint();
      } catch { postMessage({ failed: true }); }
    };
    setInterval(() => {
      try { run("pageDriver.tick()"); paint(); }
      catch { postMessage({ failed: true }); }
    }, 80);
  } catch { postMessage({ failed: true }); }
};
