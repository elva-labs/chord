import { expect, test } from "@playwright/test";
import { installFakeCore, PROJECT, startNew } from "./fake";

for (const agent of ["codex", "claude-code", "antigravity"]) {
  test(`${agent} opens an MCP view with only the calls the host offers`, async ({ page }) => {
    const local = agent !== "codex";
    await installFakeCore(page, { open: [PROJECT], agents: [agent], integrable: [agent], settings: { integrated: [agent] } });
    await page.goto("/");
    await page.getByTestId("start-agent").click();
    await startNew(page);
    const html = `<button>Wait</button><script>
      const button=document.querySelector("button");
      const post=data=>parent.postMessage({jsonrpc:"2.0",...data},"*");
      let input;
      addEventListener("message",({data:m})=>{
        if(m.method==="ui/resource-teardown")post({id:m.id,result:{}});
        if(m.id===1) {
          button.dataset.calls = String(!!m.result.hostCapabilities.serverTools);
          post({method:"ui/notifications/initialized"});
        }
        if(m.method==="ui/notifications/tool-input") input=m.params.arguments.text;
        if(m.method==="ui/notifications/tool-result"){
          button.textContent=input+" "+m.params.structuredContent.count;
          post({method:"ui/notifications/size-changed",params:{height:240}});
        }
        if(m.id===2) button.textContent=m.result?.content[0].text??"Denied";
      });
      button.onclick=()=>post({method:"tools/call",id:2,params:{name:"echo",arguments:{text:"again"}}});
      post({method:"ui/initialize",id:1,params:{protocolVersion:"2026-01-26",appInfo:{name:"echo",version:"1"},appCapabilities:{}}});
    </script>`;
    await page.evaluate(`(()=>{
      const f=window.__integrated;
      window.__CHORD_CORE__.integratedMcpApp=async(id,token,action)=>{
        if(id!=="int-1"||token!=="view")throw Error();
        if(action==="read")window.reads=(window.reads||0)+1;
        if(action==="read")return {title:"Echo result",html:${JSON.stringify(html)},input:{text:"hi"},result:{content:[],structuredContent:{count:1}},tools:${local ? "[]" : '["echo"]'}};
        window.calls=(window.calls||0)+1;
        return {content:[{type:"text",text:action.arguments.text}]};
      };
      f.send("int-1",crypto.randomUUID(),"echo");
      f.startTurn("int-1");
      const call=f.startTool("int-1","mcp__demo__echo",{text:"hi"},{kind:"mcp"});
      f.finishTool("int-1",call,"echoed");
      f.endTurn("int-1");
      f.emit("int-1",{type:"mcpApp",call,token:"view",server:"demo"});
    })()`);
    const app = page.getByTestId("mcp-app");
    await expect(app).toContainText("demo");
    await expect(app).toBeInViewport();
    await expect(app).toContainText("echo");
    await expect(app.getByRole("button", { name: "Open echo", exact: true })).toBeVisible();
    await expect(page.getByTestId("app-frame")).toHaveCount(0);
    await expect(page.getByTestId("work-steps")).toHaveCount(0);
    expect(await page.evaluate("window.reads")).toBeUndefined();
    await page.getByTestId("work-line").click();
    await page.getByTestId("step-row").click();
    await expect(page.getByTestId("step-output")).toContainText("echoed");
    await expect(page.getByTestId("work").getByTestId("mcp-app")).toHaveCount(0);
    await page.getByTestId("app-open").click();
    const frame = page.getByTestId("app-frame");
    const button = frame.contentFrame().frameLocator("iframe").getByRole("button");
    await expect(button).toHaveText("hi 1");
    await expect(frame).toHaveAccessibleName("Echo result");
    await expect(app).toContainText("Echo result · demo");
    await expect(app.getByTestId("app-close")).toHaveAccessibleName("Close Echo result");
    await expect(frame).toHaveCSS("height", "240px");
    await page.evaluate(() => window.postMessage({jsonrpc:"2.0",method:"tools/call",id:2,params:{name:"echo"}},"*"));
    await button.click();
    const prompt = page.getByTestId("app-consent");
    await expect(button).toHaveAttribute("data-calls", String(!local));
    if (local) {
      await expect(button).toHaveText("Denied");
      await expect(prompt).toHaveCount(0);
      expect(await page.evaluate("window.calls")).toBeUndefined();
      await page.getByTestId("app-close").click();
      await expect(frame).toHaveCount(0);
      return;
    }
    await expect(prompt).toContainText("again");
    await expect(page.getByRole("alertdialog")).toHaveAccessibleName("Run echo on demo?");
    await expect(prompt.getByTestId("app-deny")).toBeFocused();
    if (process.env.CHORD_APP_SHOTS && agent === "codex" && test.info().project.name === "chromium") {
      for (const look of ["modern", "terminal"]) for (const theme of ["light", "dark"]) {
        await page.emulateMedia({ colorScheme: theme as "light" | "dark" });
        await page.evaluate(async ({ look, choice }) => {
          const module = "/src/lib/themePaint.svelte.ts";
          const { theme, paintTheme } = await import(module);
          theme.look = look;
          theme.choice = choice;
          paintTheme();
        }, { look, choice: theme });
        await page.getByTestId("mcp-app").screenshot({ path: `${process.env.CHORD_APP_SHOTS}/${look}-${theme}.png` });
      }
    }

    await page.keyboard.press("End");
    await expect(prompt.getByTestId("app-allow")).toBeFocused();
    await page.keyboard.press("Home");
    await page.keyboard.press("Enter");
    await expect(frame).toBeFocused();
    await expect(button).toHaveText("Denied");
    expect(await page.evaluate("window.calls")).toBeUndefined();
    await button.click();
    await expect(prompt.getByTestId("app-deny")).toBeFocused();
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("Enter");
    await expect(frame).toBeFocused();
    await expect(button).toHaveText("again");
    await button.click();
    await expect(prompt.getByTestId("app-deny")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(frame).toBeFocused();
    await button.click();
    await expect(prompt).toBeVisible();
    await page.getByTestId("app-close").click();
    await expect(frame).toHaveCount(0);
    await expect(page.getByTestId("app-open")).toBeFocused();
    await page.getByTestId("app-open").click();
    await expect(button).toHaveText("hi 1");
    await button.evaluate(() => { location.href = "https://away.example/"; });
    await expect(frame).toHaveCount(0);
    await page.evaluate("window.__CHORD_CORE__.integratedMcpApp=async()=>{throw Error()}");
    await page.getByTestId("app-open").click();
    await expect(app).toContainText("App unavailable. echoed");
    await expect(frame).toHaveCount(0);
    await expect(page.getByTestId("step-output")).toBeVisible();
  });
}

test("present_app keeps its state across the virtual window and stays closed after dismissal", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], agents: ["codex"], integrable: ["codex"], settings: { integrated: ["codex"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const composer = page.getByTestId("composer-input");
  await composer.focus();
  const html = `<title>Delivery estimate</title><style>body{font:15px system-ui;padding:20px}button{padding:5px 14px}</style>
    <h3>Delivery estimate</h3><button autofocus>One day</button><script>
    const button=document.querySelector("button");
    const post=data=>parent.postMessage({jsonrpc:"2.0",...data},"*");
    button.focus();
    button.onclick=()=>button.textContent="Two days";
    addEventListener("message",({data:m})=>{
      if(m.id===1) post({method:"ui/notifications/initialized"});
      if(m.method==="ui/notifications/tool-result") {
        button.focus();
        post({method:"ui/notifications/size-changed",params:{height:180}});
      }
      if(m.method==="ui/resource-teardown")post({id:m.id,result:{}});
    });
    post({method:"ui/initialize",id:1,params:{protocolVersion:"2026-01-26",appInfo:{name:"days",version:"1"},appCapabilities:{}}});
    </script>`;
  await page.evaluate(`(()=>{
    const f=window.__integrated,id="int-1";
    window.reads=0;
    window.__CHORD_CORE__.integratedMcpApp=async()=>{
      window.reads++;
      return {html:${JSON.stringify(html)},input:{},result:{content:[]},tools:[]};
    };
    f.send(id,crypto.randomUUID(),"Estimate delivery");
    f.startTurn(id);
    const call=f.startTool(id,"mcp__chord__present_app",{},{kind:"mcp"});
    f.finishTool(id,call,"Estimate ready");
    f.emit(id,{type:"mcpApp",call,token:"days",title:"Delivery estimate",server:"chord",tool:"present_app",autoOpen:true});
    f.emit(id,{type:"text",block:"next",parent:null,text:"Adjust the estimate above.",done:false});
  })()`);
  const thread = page.getByTestId("thread");
  const frame = page.getByTestId("app-frame");
  const button = frame.contentFrame().frameLocator("iframe").getByRole("button");
  await expect(frame).toHaveCSS("height", "180px");
  await expect(frame).toHaveAccessibleName("Delivery estimate");
  await expect(page.getByTestId("mcp-app")).toHaveText("Delivery estimate Close");
  await expect(composer).toBeFocused();
  await expect(page.getByTestId("work-steps")).toHaveCount(0);
  await expect(page.getByTestId("agent-text")).toBeInViewport();
  expect((await frame.boundingBox())!.y).toBeLessThan((await page.getByTestId("agent-text").boundingBox())!.y);
  if (process.env.CHORD_APP_SHOTS && test.info().project.name === "chromium") {
    for (const colorScheme of ["light", "dark"] as const) {
      await page.emulateMedia({ colorScheme });
      await page.getByTestId("conversation").screenshot({ path: `${process.env.CHORD_APP_SHOTS}/inline-${colorScheme}.png` });
    }
  }
  await page.evaluate(`window.__integrated.emit("int-1", {
    type:"text",block:"next",parent:null,text:" More options follow.",done:false
  })`);
  await button.evaluate(() => parent.postMessage({
    jsonrpc: "2.0", method: "ui/notifications/size-changed", params: { height: 9000 },
  }, "*"));
  await expect(frame).toHaveCSS("height", "540px");
  await expect(page.getByTestId("agent-text")).toContainText("More options follow.");
  await expect.poll(() => thread.evaluate(node => node.scrollHeight - node.clientHeight - node.scrollTop)).toBeLessThan(2);
  await button.click();
  await expect(button).toHaveText("Two days");
  await composer.focus();
  await page.evaluate(`(()=>{
    const f=window.__integrated,id="int-1";
    f.emit(id,{type:"text",block:"next",parent:null,text:"Adjust the estimate above.",done:true});
    f.endTurn(id);
    for(let i=0;i<100;i++){
      f.send(id,crypto.randomUUID(),"Question "+i);
      f.startTurn(id);
      f.emit(id,{type:"text",block:"reply"+i,parent:null,text:"Reply "+i,done:true});
      f.endTurn(id);
    }
  })()`);
  const last = page.getByText("Reply 99", { exact: true });
  await expect(last).toBeInViewport();
  await expect(frame).toBeHidden();
  await thread.press("Home");
  await expect(frame).toBeInViewport();
  await expect(button).toHaveText("Two days");
  await page.getByTestId("app-close").click();
  await expect(frame).toHaveCount(0);
  await thread.press("End");
  await expect(last).toBeInViewport();
  await expect(page.getByTestId("app-open")).toHaveCount(0);
  await thread.press("Home");
  await expect(page.getByTestId("app-open")).toBeInViewport();
  expect(await page.evaluate("window.reads")).toBe(1);
  await page.getByTestId("app-open").click();
  await expect(button).toHaveText("One day");
});

test("only Open can replace a running app when the window is full", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], agents: ["codex"], integrable: ["codex"], settings: { integrated: ["codex"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await page.evaluate(`(()=>{
    const f=window.__integrated,id="int-1";
    window.fail=[];
    window.__CHORD_CORE__.integratedMcpApp=()=>new Promise((_,reject)=>window.fail.push(reject));
    f.send(id,crypto.randomUUID(),"Compare four estimates");
    f.startTurn(id);
    for(let i=0;i<4;i++){
      const call=f.startTool(id,"mcp__chord__present_app",{},{kind:"mcp"});
      f.finishTool(id,call,"Estimate "+i);
      f.emit(id,{type:"mcpApp",call,token:"view"+i,server:"chord",tool:"present_app",autoOpen:true});
    }
    f.endTurn(id);
  })()`);
  const apps = page.getByTestId("mcp-app");
  await expect(apps.last()).toHaveText("App Open");
  await expect(apps.last().getByTestId("app-open")).toBeVisible();
  await expect(page.getByTestId("app-close")).toHaveCount(3);
  await apps.last().getByTestId("app-open").click();
  await expect(apps.first().getByTestId("app-open")).toBeVisible();
  await expect.poll(async () => (await apps.last().boundingBox())?.height).toBeGreaterThanOrEqual(300);
  await page.evaluate("window.fail.forEach(reject=>reject(Error('expired')))");
  await expect(apps.last()).toContainText("App unavailable. Estimate 3");
  await expect(apps.first()).not.toContainText("unavailable");
  await expect(page.getByTestId("app-close")).toHaveCount(0);
  await expect(page.getByTestId("app-frame")).toHaveCount(0);
});

test("background presentations wait for their conversation and share the window limit", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], agents: ["codex"], integrable: ["codex"], settings: { integrated: ["codex"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const first = await page.getByTestId("session-row").evaluate(node => node.closest("[data-row]")!.getAttribute("data-row"));
  await page.locator(`[data-row="project:${PROJECT}"]`).getByTestId("project-new-session").click();
  await startNew(page);
  await expect(page.getByTestId("conversation")).toHaveCount(2);
  await page.evaluate(`(()=>{
    const f=window.__integrated;
    window.__CHORD_CORE__.integratedMcpApp=()=>new Promise(()=>{});
    for(const id of ["int-1","int-2"]){
      f.send(id,crypto.randomUUID(),"Compare estimates");
      f.startTurn(id);
      for(let i=0;i<2;i++){
        const call=f.startTool(id,"mcp__chord__present_app",{},{kind:"mcp"});
        f.finishTool(id,call,"Estimate "+i);
        f.emit(id,{type:"mcpApp",call,token:id+i,server:"chord",tool:"present_app",autoOpen:true});
      }
      f.endTurn(id);
    }
  })()`);
  const loading = page.getByTestId("app-close");
  await expect(page.getByTestId("mcp-app")).toHaveCount(4);
  await expect(loading).toHaveCount(2);
  await page.locator(`[data-row="${first}"]`).getByTestId("session-row").click();
  await expect(loading).toHaveCount(3);
  await expect(page.getByTestId("app-open")).toBeVisible();
});
