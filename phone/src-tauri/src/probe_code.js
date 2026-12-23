/* Enters `code` as the page does with a typed one, and shows the answer over
   the whole page, where a check that only sees the screen reads it. */
async (code) => {
  const { invoke } = window.__TAURI_INTERNALS__;
  while ((await invoke("pairing")).state === "starting") {
    await new Promise((again) => setTimeout(again, 50));
  }
  const answer = await invoke("pair_code", { code }).then(
    (view) => `Taken: ${view.state}`,
    (refused) => `Refused: ${refused.message}`,
  );
  document.querySelector("#probe-code")?.remove();
  const shown = document.createElement("p");
  shown.id = "probe-code";
  shown.textContent = answer;
  shown.style.cssText = "position:fixed;inset:0;z-index:9999;margin:0;padding:120px 24px;background:#fff;color:#000;font:24px sans-serif";
  document.body.append(shown);
}
