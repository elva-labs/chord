import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, PROJECT, startNew } from "./fake";

// Match WebView2, where the app can run in another renderer process.
test.use({
  launchOptions: async ({ browserName }, use) => {
    await use(browserName === "chromium" ? { args: ["--site-per-process"] } : {});
  },
});

async function openApp(page: Page) {
  await installFakeCore(page, { open: [PROJECT], agents: ["codex"], integrable: ["codex"], settings: { integrated: ["codex"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const html = `<button>Choose</button><label for="name">Name</label><input id="name">
    <select size="2"><option selected>First</option><option>Second</option></select>
    <p tabindex="-1" style="margin-top:1000px">More choices</p>
    <script>
      const post=data=>parent.postMessage({jsonrpc:"2.0",...data},"*");
      addEventListener("message",({data:m})=>{
        if(m.id===1) post({method:"ui/notifications/initialized"});
      });
      post({method:"ui/initialize",id:1,params:{protocolVersion:"2026-01-26",appInfo:{name:"pick",version:"1"},appCapabilities:{}}});
    </script>`;
  await page.evaluate(`(()=>{
    const f=window.__integrated,id="int-1";
    window.__CHORD_CORE__.integratedMcpApp=async()=>({html:${JSON.stringify(html)},input:{},result:{content:[]},tools:[]});
    for(let i=0;i<30;i++){
      f.send(id,crypto.randomUUID(),"Question "+i);
      f.turn(id,"Earlier "+i);
    }
    f.send(id,crypto.randomUUID(),"Show choices");
    f.startTurn(id);
    const call=f.startTool(id,"mcp__chord__present_app",{},{kind:"mcp"});
    f.finishTool(id,call,"Ready");
    f.emit(id,{type:"mcpApp",call,token:"choices",server:"chord",tool:"present_app",autoOpen:true});
    f.endTurn(id);
  })()`);
  const frame = page.getByTestId("app-frame");
  await expect(frame).toBeInViewport();
  return frame.contentFrame().frameLocator("iframe");
}

test("clicks from the composer give the app control of typing", async ({ page }) => {
  const app = await openApp(page);
  const composer = page.getByTestId("composer-input");
  const input = app.getByRole("textbox");
  await composer.fill("Draft");
  for (const control of [input, input, app.getByText("Name")]) {
    await composer.click();
    await control.click();
    // Focus restoration runs on the window's next paint.
    await page.evaluate(() => new Promise(requestAnimationFrame));
    await page.keyboard.type("Ada");
    await expect(input).toHaveValue("Ada");
    await expect(composer).toHaveValue("Draft");
    await input.clear();
  }
  await composer.click();
  const select = app.getByRole("listbox");
  await select.click({ position: { x: 8, y: 8 } });
  await page.evaluate(() => new Promise(requestAnimationFrame));
  await page.keyboard.press("ArrowDown");
  await expect(select).toHaveValue("Second");
  await expect(composer).toHaveValue("Draft");
});

test("a previously clicked app cannot redirect typing from Find", async ({ page, browserName }) => {
  const app = await openApp(page);
  await app.getByRole("button").click();
  await page.getByTestId("composer-input").click();
  await page.keyboard.press("ControlOrMeta+f");
  const find = page.getByTestId("conversation-find-input");
  await expect(find).toBeFocused();
  const input = app.getByRole("textbox");
  await input.evaluate(node => (node as HTMLInputElement).select());
  await expect(find).toBeFocused();
  await page.keyboard.type("one");
  await input.evaluate(node => { window.focus(); node.focus(); });
  await expect(find).toBeFocused();
  await page.keyboard.type("two");
  await expect(find).toHaveValue("onetwo");
  if (browserName === "webkit") {
    // Target the relay directly to exercise the window's focus guard.
    await input.evaluate(() => parent.focus());
    await expect(find).toBeFocused();
  }
  await expect(input).toHaveValue("");
});

for (const method of ["scrollIntoView", "scrollIntoViewIfNeeded", "focus"] as const) {
  test(`an app calling ${method} leaves the reader in place`, async ({ page }) => {
    const app = await openApp(page);
    const thread = page.getByTestId("thread");
    await app.getByRole("textbox").click();
    await thread.hover({ position: { x: 8, y: 30 } });
    await page.mouse.wheel(0, -1800);
    await expect(page.getByTestId("app-frame")).not.toBeInViewport();
    const top = await thread.evaluate(node => node.scrollTop);
    const more = app.getByText("More choices");
    await more.evaluate((node, method) => {
      if (method === "focus") node.focus({ preventScroll: false });
      else if (method === "scrollIntoView") node.scrollIntoView({ block: "center" });
      else (node as HTMLElement & { scrollIntoViewIfNeeded(): void }).scrollIntoViewIfNeeded();
    }, method);
    if (method === "focus") {
      await expect(more).toBeFocused();
      expect(await more.evaluate(() => window.scrollY)).toBe(0);
    } else {
      await expect.poll(() => more.evaluate(() => window.scrollY)).toBeGreaterThan(0);
    }
    await expect.poll(() => thread.evaluate(node => node.scrollTop)).toBe(top);
    await expect(page.getByTestId("app-frame")).not.toBeInViewport();
  });
}

test("after a click the app cannot focus its input while the user types", async ({ page }) => {
  const app = await openApp(page);
  const composer = page.getByTestId("composer-input");
  const input = app.getByRole("textbox");
  await app.getByRole("button").click();
  await composer.click();
  await input.evaluate(node => node.focus());
  await page.keyboard.type("mine");
  await expect(composer).toBeFocused();
  await expect(composer).toHaveValue("mine");
  // Native selection can move focus without calling the app's focus method.
  await input.evaluate(node => (node as HTMLInputElement).select());
  await expect(composer).toBeFocused();
  await input.click();
  await page.keyboard.type("inside");
  await expect(input).toHaveValue("inside");
});

test("the app cannot create a peer connection directly or in a nested document", async ({ page, browserName }) => {
  const app = await openApp(page);
  const button = app.getByRole("button");
  const direct = await button.evaluate(() => {
    try {
      new RTCPeerConnection().close();
      return "connected";
    } catch {
      return ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCDataChannel", "RTCDtlsTransport",
        "RTCIceTransport", "RTCSctpTransport"].every(key => {
          const descriptor = Object.getOwnPropertyDescriptor(window, key);
          return descriptor && !descriptor.configurable && !descriptor.writable && descriptor.value === undefined;
        });
    }
  });
  expect(direct).toBe(true);

  for (const kind of ["about:blank", "srcdoc", "javascript:"]) {
    // Chromium rejects the javascript: navigation without firing load.
    const rejected = browserName === "chromium" && kind === "javascript:"
      ? page.waitForEvent("console", message => /JavaScript URL.*Content Security Policy/i.test(message.text()))
      : null;
    const access = await button.evaluate(async (_, { kind, loads }) => {
      const child = document.createElement("iframe");
      child.name = kind;
      const code = `window.name = "ran"; new RTCPeerConnection().close(); window.name = "connected";`;
      if (kind === "srcdoc") child.srcdoc = "<script>" + code + "</script>";
      else child.src = kind === "javascript:" ? kind + code : kind;
      const loaded = new Promise<void>(resolve => child.onload = () => resolve());
      document.body.append(child);
      function attempt() {
        try {
          const win = child.contentWindow as Window & typeof globalThis;
          new win.RTCPeerConnection().close();
          return "connected";
        } catch (error) {
          return (error as Error).name;
        }
      }
      const initial = attempt();
      if (loads) await loaded;
      return [initial, attempt()];
    }, { kind, loads: !rejected });
    await rejected;
    expect(access).toEqual(["SecurityError", "SecurityError"]);
    const nested = app.locator(`iframe[name="${kind}"]`).contentFrame();
    expect(await nested.locator("html").evaluate(() => window.name)).toBe(kind);
  }
});
