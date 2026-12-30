import { expect,test } from "@playwright/test";
import { PROJECT,SESSION_STORE_FILE,installFakeCore, openEarlier } from "./fake";
test("reads older conversations eight at a time from the quiet line",async({page})=>{
 const ids=Array.from({length:30},(_,i)=>`page-${i}`);
 await installFakeCore(page,{open:[PROJECT],settings:{integrated:["claude-code"]},transcripts:ids.map((id,i)=>({id,modified:Math.floor(Date.now()/1000)-30+i,size:100,title:`Page ${i}`}))});
 await page.addInitScript(({project,file,ids})=>{
  localStorage.setItem(file,JSON.stringify({version:1,revision:1,mine:{[project]:ids},names:{},ownNames:[],placeholderNames:[],tokens:{},continuations:Object.fromEntries(ids.slice(1).map((id,i)=>[id,{from:ids[i],back:null,took:ids[i]}]))}));
 },{project:PROJECT,file:SESSION_STORE_FILE,ids});
 await page.goto("/");
 await openEarlier(page);
 await expect(page.getByTestId("past-session")).toHaveCount(1);
 await page.evaluate((ids)=>{const f=(window as unknown as {__integrated:{transcript:(id:string,items:unknown[],agent:string)=>void}}).__integrated;ids.forEach((id,i)=>f.transcript(id,[{at:i+1,event:{type:"message",message:id,state:"sent",error:null,text:`Message ${i}`,images:[]}}],"claude-code"));},ids);
 await page.getByTestId("past-session").click();
 const more=page.getByTestId("show-earlier-messages");
 await expect(more).toBeVisible();
 const count=()=>page.evaluate(()=>(window as unknown as {__integrated:{calls:{method:string}[]}}).__integrated.calls.filter(c=>c.method==="history").length);
 await expect.poll(count).toBe(8);
 for(const total of [16,24,30]) {await more.click();await expect.poll(count).toBe(total);}
 await expect(more).toHaveCount(0);
 await expect(page.getByTestId("user-message").filter({hasText:"Message 0"})).toBeVisible();
});

test("keeps what was on screen where it stood as earlier messages come above",async({page})=>{
 const ids=Array.from({length:20},(_,i)=>`page-${i}`);
 await installFakeCore(page,{open:[PROJECT],settings:{integrated:["claude-code"]},transcripts:ids.map((id,i)=>({id,modified:Math.floor(Date.now()/1000)-30+i,size:100,title:`Page ${i}`}))});
 await page.addInitScript(({project,file,ids})=>{
  localStorage.setItem(file,JSON.stringify({version:1,revision:1,mine:{[project]:ids},names:{},ownNames:[],placeholderNames:[],tokens:{},continuations:Object.fromEntries(ids.slice(1).map((id,i)=>[id,{from:ids[i],back:null,took:ids[i]}]))}));
 },{project:PROJECT,file:SESSION_STORE_FILE,ids});
 await page.goto("/");
 await page.evaluate((ids)=>{const f=(window as unknown as {__integrated:{transcript:(id:string,items:unknown[],agent:string)=>void}}).__integrated;ids.forEach((id,i)=>f.transcript(id,Array.from({length:6},(_,n)=>({at:i*10+n+1,event:{type:"message",message:`${id}-${n}`,state:"sent",error:null,text:`Message ${i}.${n}`,images:[]}})),"claude-code"));},ids);
 await openEarlier(page);
 await page.getByTestId("past-session").click();
 const first=page.getByTestId("user-message").filter({hasText:"Message 12.0"});
 const more=page.getByTestId("show-earlier-messages");
 await expect(more).toBeAttached();
 await more.scrollIntoViewIfNeeded();
 await expect(first).toBeInViewport();
 const was=(await first.boundingBox())!.y;
 await more.click();
 await expect(page.getByTestId("user-message").filter({hasText:"Message 11.5"})).toBeAttached();
 await expect.poll(async()=>Math.abs(((await first.boundingBox())?.y??9999)-was)).toBeLessThan(3);
});

test("the first history read uses the core's repaired chain", async ({page}) => {
  const ids = ["a","b","c"];
  await installFakeCore(page, { open:[PROJECT], settings:{integrated:["claude-code"]},
    transcripts:ids.map((id,i)=>({id,modified:Math.floor(Date.now()/1000)-3+i,size:100,title:"Page "+id})) });
  await page.addInitScript(({project,file,ids}) => {
    const link = {from:"a",back:null,took:"a"};
    localStorage.setItem(file,JSON.stringify({version:1,revision:1,mine:{[project]:ids},names:{},ownNames:[],placeholderNames:[],tokens:{},continuations:{b:link,c:link}}));
  },{project:PROJECT,file:SESSION_STORE_FILE,ids});
  await page.goto("/");
  await openEarlier(page);
  await expect(page.getByTestId("past-session").first()).toBeVisible();
  await page.evaluate(ids => {
    const w=window as unknown as {__integrated:{transcript:(id:string,items:unknown[],agent:string)=>void};__CHORD_CORE__:{historyLineage:()=>Promise<string[]>}};
    w.__CHORD_CORE__.historyLineage = async () => ids;
    ids.forEach((id,i)=>w.__integrated.transcript(id,[{at:i+1,event:{type:"message",message:id,state:"sent",error:null,text:"Message "+id,images:[]}}],"claude-code"));
  },ids);
  await page.getByTestId("past-session").filter({hasText:"Page c"}).click();
  await expect(page.getByTestId("user-message")).toHaveText([/Message a/,/Message b/,/Message c/]);
});
