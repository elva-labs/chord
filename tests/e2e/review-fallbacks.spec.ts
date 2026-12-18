import { expect, test, type Page } from "@playwright/test";
import { PROJECT, SETTINGS_FILE, installFakeCore, startNew } from "./fake";

const role = { shipped:"Reviewer",title:"Reviewer",description:"Reviews the change.\n\nCheck the evidence and report findings.",model:{harness:"claude-code",model:"opus"},effort:"high",readsOnly:true,fallbacks:[{harness:"codex",model:"gpt-5.4",effort:"high",account:"Review"},{harness:"claude-code",model:"sonnet",effort:"high",account:null}] };
const accounts = { list:{Review:{directories:{codex:"~/.codex-review","claude-code":"~/.claude-review"}}},everywhere:null,overrides:{} };
const signature = {harness:"codex",model:"gpt-5.4",effort:"high",account:"Review",directory:"~/.codex-review"};
function attempt(lead:string, over:Record<string,unknown>={}) {
  return {token:"replacement",lead,review:"cache-review",role:"Reviewer",scope:{gate:1,on:"change",plan:null,folder:PROJECT,round:1},worktree:PROJECT,brief:"Review the cache change.",findings:"Rename evidence checked; regression tests remain.",signature,choice:1,state:"active",resetsAt:null,reason:"Opus reached its usage limit",launch:{project:PROJECT,harness:"claude-code",mode:"default",account:{codex:"~/.codex-review"},instructions:role.description,choices:role.fallbacks},...over};
}
function state(lead:string, limited=false, finished=false) {
  const first=attempt(lead,{token:"primary",choice:0,state:"superseded",limitedAt:1,signature:{...signature,harness:"claude-code",model:"opus",directory:"~/.claude-review"},resetsAt:4_000_000_000});
  const next=attempt(lead,limited?{state:"limited",resetsAt:4_000_003_600}:finished?{state:"completed"}:{});
  return {run:{lead,team:{name:"Solo with a review",members:[{agent:"Reviewer",models:[]}],gates:[{who:"Reviewer",when:"change"}]},folder:PROJECT,base:"a",at:1},plan:{version:1,text:"Fix rename invalidation.",paths:[],hash:"plan",at:1},places:[{folder:PROJECT,base:"a",start:"a",head:"b",tree:{ok:"tree"},change:{ok:"change"},changed:{ok:["src/cache.ts"]},merged:false}],gone:[],paths:["src/cache.ts"],gates:[{gate:{id:1,who:"Reviewer",when:"change",touches:[],rounds:3,added:false},standing:finished?"approved":"waiting",asks:0,atLimit:false,reason:finished?null:"Reviewer has not reviewed the change",verdict:finished?{id:"v1",gate:1,token:"replacement",agent:"Reviewer",agentVersion:null,on:"change",plan:null,folder:PROJECT,brief:"Review the cache change.",approved:true,findings:"I checked rename invalidation and the regression tests. No blocking findings.",followUps:"",tree:null,at:1_790_000_000}:null,waiver:null,kept:null,folders:[]}],members:[],attempts:limited?[first,{...next,state:"superseded"},attempt(lead,{token:"third",choice:2,state:"limited",signature:{...signature,harness:"claude-code",model:"sonnet",directory:"~/.claude-review"},resetsAt:4_000_000_000})]:[first,next],line:"Gates 0 of 1",buildingHeld:null,handingOverHeld:"Reviewer has not reviewed the change",uncommittedHeld:null,waitsForTheUser:false,reasonMost:500};
}
async function leadToken(page:Page) {
  return page.evaluate(()=>((window as unknown as {__integrated:{calls:{method:string;options?:{token?:string}}[]}}).__integrated.calls.filter(c=>c.method==="start").at(-1)?.options?.token)!);
}
async function putState(page:Page, lead:string, limited=false, finished=false) {
  await page.evaluate(({lead,state})=>{ const w=window as unknown as {__runs:Record<string,unknown>;__runChanged:(event:{lead:string})=>void}; (w.__runs ??={})[lead]=state; w.__runChanged({lead}); },{lead,state:state(lead,limited,finished)});
  await expect(page.getByTestId("gate-line")).toBeVisible();
}

for (const look of ["modern","terminal"] as const) for (const appearance of ["light","dark"] as const) {
  test(`${look} ${appearance}: edit saved fallback order, effort and accounts`,async({page})=>{
    await installFakeCore(page,{open:[PROJECT],agents:["claude-code","codex"],integrable:["claude-code","codex"],settings:{look,appearance,agents:[role],accounts}});
    await page.goto("/");
    await expect(page.locator("section[data-pane='agent']")).toBeVisible();
    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-agents").click();
    const frame=await page.getByTestId("settings").boundingBox();
    await page.locator('[data-agent="chord:Reviewer"]').click();
    expect(await page.getByTestId("settings").boundingBox()).toEqual(frame);
    expect((await page.getByTestId("agent-description").boundingBox())!.height).toBeGreaterThanOrEqual(196);
    const editor=page.getByTestId("agent-fallbacks");
    await expect(editor).toBeVisible();
    await expect(editor.getByTestId("agent-fallback-row")).toHaveCount(2);
    const box=await editor.boundingBox(); expect(box!.width).toBeGreaterThan(300);
    await editor.scrollIntoViewIfNeeded();
    await expect(editor).toContainText("Tried in order when a usage limit stops a review.");
    await expect(editor).toContainText("Once saved, these start without asking, unless every start is asked about.");
    await expect(editor).not.toContainText("Login:");
    await page.getByTestId("agent-save").scrollIntoViewIfNeeded();
    const save=await page.getByTestId("agent-save").boundingBox();
    const dialog=await page.getByTestId("settings").boundingBox();
    expect(save!.y+save!.height).toBeLessThan(dialog!.y+dialog!.height);
    await page.screenshot({path:test.info().outputPath(`editor-${look}-${appearance}.png`)});
    await editor.getByRole("button",{name:"Move choice 1. Use Up or Down",exact:true}).focus();
    await page.keyboard.press("ArrowDown");
    await expect(editor.getByTestId("agent-fallback-row").nth(1)).toContainText("gpt-5.4");
    await page.getByLabel("Effort for choice 2",{exact:true}).selectOption("low");
    await page.getByLabel("Fallback to add",{exact:true}).selectOption("claude-code:opus");
    await editor.getByRole("button",{name:"Add choice",exact:true}).click();
    await expect(page.getByTestId("agent-save")).toBeDisabled();
    await page.getByLabel("Account for choice 3",{exact:true}).selectOption("Review");
    await expect(page.getByTestId("agent-save")).toBeEnabled();
    await page.getByTestId("agent-save").click();
    await expect.poll(()=>page.evaluate((key)=>JSON.parse(localStorage.getItem(key)!).agents[0].fallbacks,SETTINGS_FILE)).toEqual([role.fallbacks[1],{...role.fallbacks[0],effort:"low"},{harness:"claude-code",model:"opus",effort:null,account:"Review"}]);
  });

  test(`${look} ${appearance}: gate shows takeover and pending resets`,async({page})=>{
    await installFakeCore(page,{open:[PROJECT],settings:{look,appearance,integrated:["claude-code"],agents:[role],accounts}});
    await page.goto("/"); await page.getByTestId("start-agent").click(); await startNew(page);
    await expect(page.getByTestId("composer-input")).toBeFocused();
    const lead=await leadToken(page); await putState(page,lead);
    await expect(page.getByTestId("gate-line-why")).toContainText("gpt-5.4");
    await expect(page.getByTestId("gate-line-why")).toContainText("usage limit");
    await page.getByTestId("gate-line").click();
    const row=page.getByTestId("gate-row"); await expect(row.getByTestId("gate-fallback-line")).toBeVisible();
    await row.getByTestId("gate-open").click();
    await expect(page.getByTestId("gate-attempts")).toContainText("Account: Review");
    await expect(page.getByTestId("gate-attempts")).toContainText("Round 1");
    await expect(page.getByTestId("gate-attempts")).toContainText("Reads only");
    await page.screenshot({path:test.info().outputPath(`gate-${look}-${appearance}.png`)});
    await page.keyboard.press("Escape"); await putState(page,lead,true);
    await expect(page.getByTestId("gate-line-why")).toContainText("Earliest reset");
    await page.getByTestId("gate-row").getByTestId("gate-open").click();
    await expect(page.getByTestId("gate-attempts")).toContainText("· Reset ");
    await page.screenshot({path:test.info().outputPath(`pending-${look}-${appearance}.png`)});
    await expect(page.getByTestId("conduct-allow")).toBeHidden();
    await page.keyboard.press("Escape"); await putState(page,lead,false,true);
    await page.getByTestId("gate-row").getByTestId("gate-open").click();
    await expect(page.getByTestId("gate-record-verdict")).toContainText("Approved");
    await expect(page.getByTestId("gate-attempts")).toContainText("Reviewed by");
    await expect(page.getByTestId("gate-attempts")).toContainText("Continued after Claude Code · Opus reached its usage limit.");
    await expect(page.getByTestId("gate-attempts")).not.toContainText("Directory");
    await page.screenshot({path:test.info().outputPath(`record-${look}-${appearance}.png`)});
  });
}

for (const askEveryStart of [false,true]) test(`saved takeover ${askEveryStart ? "asks when every start asks" : "starts without another question"}`,async({page})=>{
  await installFakeCore(page,{open:[PROJECT],agents:["claude-code","codex"],integrable:["claude-code","codex"],settings:{integrated:["claude-code","codex"],agents:[role],accounts,askEveryStart}});
  await page.goto("/"); await page.getByTestId("start-agent").click(); await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
  const lead=await leadToken(page);
  await page.evaluate(({lead,prepared,project})=>{
    const w=window as unknown as {__reviewNext:Record<string,unknown>;__conductRequest:(r:unknown)=>void};
    w.__reviewNext={primary:prepared};
    w.__conductRequest({id:"takeover",tool:"review_takeover",cwd:project,session:lead,arguments:{token:"primary",project}});
  },{lead,prepared:{...attempt(lead),foreignTranscript:"PRIVATE TRANSCRIPT MUST NOT TRANSFER"},project:PROJECT});
  if(askEveryStart){ await expect(page.getByTestId("conduct-once")).toBeVisible(); await page.getByTestId("conduct-once").click(); }
  else await expect(page.getByTestId("conduct-allow")).toBeHidden();
  await expect.poll(()=>page.evaluate(()=>((window as unknown as {__integrated:{calls:{method:string;options?:{token?:string}}[]}}).__integrated.calls.filter(c=>c.method==="start"&&c.options?.token==="replacement").length))).toBe(1);
  const called=await page.evaluate(()=>((window as unknown as {__integrated:{calls:{method:string;options?:Record<string,unknown>;text?:string}[]}}).__integrated.calls));
  const start=called.find(c=>c.method==="start"&&c.options?.token==="replacement")!.options!;
  expect(start.readsOnly).toBe(true);
  expect(start.model).toBe("gpt-5.4");
  expect(start.configDir).toBe("~/.codex-review");
  expect(start.cwd).toBe(PROJECT);
  expect(JSON.stringify(called)).toContain("Rename evidence checked");
  expect(JSON.stringify(called)).not.toContain("PRIVATE TRANSCRIPT MUST NOT TRANSFER");
  await expect(page.getByTestId("started-session")).not.toContainText("usage limit");
});


test("reorders by drag, removes unavailable choices and cancels without saving", async({page})=>{
  await installFakeCore(page,{open:[PROJECT],settings:{agents:[role],accounts}});
  await page.goto("/"); await expect(page.locator("section[data-pane='agent']")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+,"); await page.getByTestId("settings-tab-agents").click();
  await page.locator('[data-agent="chord:Reviewer"]').click();
  const rows=page.getByTestId("agent-fallback-row");
  await expect(rows.first()).toContainText("Not installed on this machine. Skipped.");
  await rows.first().getByRole("button",{name:"Move choice 1. Use Up or Down",exact:true}).dragTo(rows.nth(1));
  await expect(rows.first()).toContainText("Sonnet");
  await page.getByRole("button",{name:"Remove choice 1",exact:true}).click();
  await expect(rows).toHaveCount(1);
  await page.getByTestId("agent-cancel").click();
  await expect.poll(()=>page.evaluate((key)=>JSON.parse(localStorage.getItem(key)!).agents[0].fallbacks,SETTINGS_FILE)).toEqual(role.fallbacks);
});

test("fallback fold is limited to read-only agents and agents with saved choices", async({page})=>{
  await installFakeCore(page,{open:[PROJECT],agents:["claude-code","codex"],integrable:["claude-code","codex"],settings:{agents:[{...role,readsOnly:false,fallbacks:[]}],accounts}});
  await page.goto("/"); await expect(page.locator("section[data-pane='agent']")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+,"); await page.getByTestId("settings-tab-agents").click();
  await page.locator('[data-agent="chord:Reviewer"]').click();
  await expect(page.getByTestId("agent-fallbacks")).toBeHidden();
  await page.getByTestId("agent-fold").click();
  await page.getByTestId("agent-files").selectOption("reads");
  await expect(page.getByTestId("agent-fallback-fold")).toHaveAttribute("aria-expanded","false");
  await page.getByTestId("agent-fallback-fold").click();
  await page.getByLabel("Fallback to add",{exact:true}).selectOption("claude-code:sonnet");
  await page.getByRole("button",{name:"Add choice",exact:true}).click();
  await page.getByTestId("agent-files").selectOption("changes");
  await expect(page.getByTestId("agent-fallbacks")).toBeVisible();
});

test("ordinary reviews with a list have no takeover record",async({page})=>{
  await installFakeCore(page,{open:[PROJECT],settings:{integrated:["claude-code"],agents:[role],accounts}});
  await page.goto("/"); await page.getByTestId("start-agent").click(); await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
  const lead=await leadToken(page);
  const ordinary=state(lead); ordinary.attempts=[attempt(lead,{choice:0,reason:null})];
  await page.evaluate(({lead,state})=>{ const w=window as unknown as {__runs:Record<string,unknown>;__runChanged:(e:{lead:string})=>void}; (w.__runs??={})[lead]=state; w.__runChanged({lead}); },{lead,state:ordinary});
  await page.getByTestId("gate-line").click(); await page.getByTestId("gate-row").getByTestId("gate-open").click();
  await expect(page.getByTestId("gate-record")).toBeVisible();
  await expect(page.getByTestId("gate-attempts")).toBeHidden();
});
