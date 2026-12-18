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
        if(action==="read")return {html:${JSON.stringify(html)},input:{text:"hi"},result:{content:[],structuredContent:{count:1}},tools:${local ? "[]" : '["echo"]'}};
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
    await page.getByTestId("work-line").click();
    await page.getByTestId("step-row").click();
    await expect(page.getByTestId("step-output")).toContainText("echoed");
    await page.getByTestId("app-open").click();
    const frame = page.getByTestId("app-frame");
    const button = frame.contentFrame().frameLocator("iframe").getByRole("button");
    await expect(button).toHaveText("hi 1");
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
    await expect(page.getByTestId("mcp-app")).toContainText("App unavailable");
    await expect(page.getByTestId("step-output")).toBeVisible();
  });
}
