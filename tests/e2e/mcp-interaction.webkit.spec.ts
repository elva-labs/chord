import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, PROJECT, startNew } from "./fake";

async function openApp(page: Page, extra = "") {
  await installFakeCore(page, { open: [PROJECT], agents: ["codex"], integrable: ["codex"], settings: { integrated: ["codex"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const html = `<button tabindex="-1">Choose</button><label for="name">Name</label><input id="name">
    <select size="2"><option selected>First</option><option>Second</option></select>
    <p tabindex="-1" style="margin-top:1000px">More choices</p>
    ${extra}
    <script>
      const post=data=>parent.postMessage({jsonrpc:"2.0",...data},"*");
      addEventListener("message",({data:m,source})=>{
        if(source!==parent) return;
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

test("inline handlers, inserted markup and runtime scripts keep their semantics", async ({ page }) => {
  const app = await openApp(page, `
    <button onclick="this.textContent='Supplied works'">Supplied</button>
    <div id="slot"></div><output></output>
    <script>
      "use strict";
      document.querySelector("output").textContent = (function() { return this === undefined; })() ? "strict" : "loose";
      document.querySelector("#slot").innerHTML = '<button title="Inserted works" onclick="this.textContent=this.title">Inserted</button>';
      const script = document.createElement("script");
      script.textContent = 'document.querySelector("output").textContent += " runtime"';
      document.body.append(script);
    </script>`);
  await app.getByRole("button", { name: "Supplied" }).click();
  await app.getByRole("button", { name: "Inserted" }).click();
  await expect(app.getByRole("button", { name: "Supplied works" })).toBeVisible();
  await expect(app.getByRole("button", { name: "Inserted works" })).toBeVisible();
  await expect(app.locator("output")).toHaveText("strict runtime");
});

test("clicks from the composer give the app control of typing", async ({ page }) => {
  const app = await openApp(page);
  const composer = page.getByTestId("composer-input");
  const input = app.getByRole("textbox");
  await composer.fill("Draft");
  for (const control of [input, input, app.getByText("Name")]) {
    await composer.click();
    await control.click();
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

test.describe("touch and keyboard entry", () => {
  test.use({ hasTouch: true });

  test("a tap and Tab both let the user type into the app", async ({ page }) => {
    const app = await openApp(page);
    const input = app.getByRole("textbox");
    const composer = page.getByTestId("composer-input");
    await composer.click();
    await input.tap();
    await page.keyboard.type("tap");
    await expect(input).toHaveValue("tap");
    await input.clear();
    await page.getByTestId("app-close").focus();
    await page.keyboard.press("Tab");
    await expect(input).toBeFocused();
    await page.keyboard.type("tab");
    await expect(input).toHaveValue("tab");
    await expect(composer).toHaveValue("");
  });
});

for (const route of ["parent", "svg", "math", "show", "showModal", "label", "autofocus"]) {
  test(`an app cannot take composer typing using ${route}`, async ({ page }) => {
    const app = await openApp(page);
    const composer = page.getByTestId("composer-input");
    await app.getByRole("button").click();
    await composer.click();
    await page.keyboard.type("keep");
    await app.getByRole("textbox").evaluate((input, route) => {
      const fake = new MessageChannel();
      fake.port1.onmessage = () => fake.port1.postMessage({check: 1, pressed: Number.MAX_SAFE_INTEGER});
      parent.postMessage("app-input", "*", [fake.port2]);
      input.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
      if (route === "parent") parent.focus();
      else if (route === "label") document.querySelector("label")!.click();
      else if (route === "autofocus") {
        const field = document.createElement("input");
        field.autofocus = true;
        document.body.append(field);
      } else if (route === "svg" || route === "math") {
        const node = document.createElementNS(route === "svg" ? "http://www.w3.org/2000/svg" :
          "http://www.w3.org/1998/Math/MathML", route) as SVGElement | MathMLElement;
        node.setAttribute("tabindex", "0");
        document.body.append(node);
        node.focus();
      } else {
        const dialog = document.createElement("dialog");
        dialog.innerHTML = "<input autofocus>";
        document.body.append(dialog);
        if (route === "show") dialog.show();
        else dialog.showModal();
      }
    }, route);
    await page.keyboard.type(" typing");
    await expect(composer).toBeFocused();
    await expect(composer).toHaveValue("keep typing");
  });
}

test("a previously clicked app cannot redirect typing from Find", async ({ page }) => {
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
  // Exercise the window guard independently of the app's parent wrapper.
  await page.getByTestId("app-frame").contentFrame().locator("iframe").evaluate(() => window.focus());
  await expect(find).toBeFocused();
  await page.keyboard.type("three");
  await expect(find).toHaveValue("onetwothree");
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
    // The wheel's scroll runs on after the app has left the view.
    const top = await thread.evaluate(async node => {
      let last = node.scrollTop;
      for (let still = 0; still < 15;) {
        await new Promise(requestAnimationFrame);
        still = node.scrollTop === last ? still + 1 : 0;
        last = node.scrollTop;
      }
      return last;
    });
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

test("the app cannot create a peer connection", async ({ page }) => {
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

  // The initial document exists until the observer gets its first turn.
  const immediate = await button.evaluate(() => {
    const child = document.createElement("iframe");
    document.body.append(child);
    try {
      const win = child.contentWindow as Window & typeof globalThis;
      new win.RTCPeerConnection().close();
      return "connected";
    } catch (error) {
      return (error as Error).name;
    }
  });
  expect(immediate).toBe("SecurityError");
});

// Log in the child itself so even a script that runs before removal is visible.
function peerScript(route: string) {
  return `console.log('nested script: ${route}'); new RTCPeerConnection().close(); console.log('nested peer: ${route}')`;
}

function nestedFrame(route: string) {
  return `<iframe srcdoc="&lt;script&gt;${peerScript(route)}&lt;/script&gt;"></iframe>`;
}

test("nested documents in markup, added subtrees and shadow roots cannot run scripts", async ({ page }) => {
  const ran: string[] = [];
  page.on("console", message => {
    if (message.text().startsWith("nested ")) ran.push(message.text());
  });
  const app = await openApp(page, `
    <output></output>
    ${nestedFrame("parsed")}
    <script>
      const block = document.createElement("section");
      block.innerHTML = ${JSON.stringify(nestedFrame("innerHTML"))};
      document.body.append(block);
      const child = document.createElement("iframe");
      child.srcdoc = "<script>${peerScript("created")}<\\/script>";
      document.body.append(child);
      const roots = ["open", "closed"].map(mode => {
        const host = document.createElement("div");
        document.body.append(host);
        const root = host.attachShadow({mode});
        root.innerHTML = mode === "open" ? ${JSON.stringify(nestedFrame("open"))} : ${JSON.stringify(nestedFrame("closed"))};
        return root;
      });
      const blank = document.createElement("iframe");
      blank.src = "about:blank";
      document.body.append(blank);
      const js = document.createElement("iframe");
      js.src = "javascript:${peerScript("javascript")}";
      document.body.append(js);
      for (const tag of ["frame", "object", "embed"]) document.body.append(document.createElement(tag));
      addEventListener("load", () => {
        const count = [document, ...roots].reduce((n, tree) =>
          n + tree.querySelectorAll("iframe,frame,object,embed").length, 0);
        document.querySelector("output").textContent = count + " embedded elements";
      });
    </script>`);
  await expect(app.locator("output")).toHaveText("0 embedded elements");
  expect(ran).toEqual([]);
});

test("focus stays with the composer when a nested window or the top window requests it", async ({ page }) => {
  const app = await openApp(page);
  const composer = page.getByTestId("composer-input");
  await app.getByRole("button").click();
  await composer.click();
  await page.keyboard.type("keep");
  await app.getByRole("textbox").evaluate(() => {
    const child = document.createElement("iframe");
    document.body.append(child);
    child.contentWindow!.focus();
  });
  await expect(composer).toBeFocused();
  await page.keyboard.type(" my");
  await app.getByRole("textbox").evaluate(() => top!.focus());
  await expect(composer).toBeFocused();
  await page.keyboard.type(" draft");
  await expect(composer).toHaveValue("keep my draft");
});
