import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, PROJECT, startNew } from "./fake";

async function openApp(page: Page) {
  await installFakeCore(page, { open: [PROJECT], agents: ["codex"], integrable: ["codex"], settings: { integrated: ["codex"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const html = `<button>Choose</button><input><p style="margin-top:1000px">More choices</p>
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

test("an app scrolling to a control leaves the reader in place", async ({ page }) => {
  const app = await openApp(page);
  const thread = page.getByTestId("thread");
  await thread.hover({ position: { x: 8, y: 30 } });
  await page.mouse.wheel(0, -1800);
  await expect(page.getByTestId("app-frame")).not.toBeInViewport();
  const top = await thread.evaluate(node => node.scrollTop);
  const more = app.getByText("More choices");
  await more.evaluate(node => node.scrollIntoView({ block: "center" }));
  await expect.poll(() => more.evaluate(() => window.scrollY)).toBeGreaterThan(0);
  await expect.poll(() => thread.evaluate(node => node.scrollTop)).toBe(top);
  await expect(page.getByTestId("app-frame")).not.toBeInViewport();
});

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
