import { scene } from "./capture";
import { open,name,say,harbor,start } from "./world";
import { team,tokens,tell } from "../../tests/e2e/teamRun";

scene("a-team-with-gates",async f=>{
  const p=f.page;
  await open(f,{teams:[team]});
  await p.keyboard.press("ControlOrMeta+\\");
  await p.locator("[data-testid=more-chip]:visible").click();
  await f.id("more-option").filter({hasText:"Agent"}).click();
  await f.id("agent-option").filter({hasText:team.name}).click();
  await f.id("composer-input").fill("Rename TokenCache to SessionCache.");
  await p.keyboard.press("Enter");
  await p.waitForFunction(()=>window.__integrated.calls.some(c=>c.method==="send"));
  const lead=(await tokens(p)).at(-1)!;
  const id=await p.evaluate(()=>window.__integrated.calls.filter(c=>c.method==="start").length);
  const own="int-"+id;
  await name(f,own);
  await f.agent(`f.startTurn("${own}")`);
  await p.clock.runFor(45000);
  const plan={who:"Security reviewer",when:"plan" as const};
  const change={who:"Reviewer",when:"change" as const};
  const members=[];
  let child;
  async function step(n:number,text:string,frames:number){
    if([1,4,5].includes(n)) await f.agent(`f.endTurn("${child.id}")`);
    const role=({0:plan.who,3:"Developer",4:change.who})[n];
    if(role){
      child=await start(f,role,["Review the plan","Build the alias","Review the change"][members.length],{},"integrated-session-"+id);
      members.push({agent:role,token:child.options.token});
    }
    await say(f,text,own);
    await tell(p,lead,{members,plan:true,changed:n>=4,gates:[
      {...plan,asks:n?1:0,standing:n>=3?"approved":"waiting"},
      {...change,standing:n>=5?"approved":n>=4?"waiting":"notNeeded"}
    ],handedOver:n===6?{line:"SessionCache with a compatibility alias",at:1798792920}:null});
    await p.evaluate(({lead,n,harbor})=>{
      const run=window.__runs[lead];
      run.run.folder=run.places[0].folder=harbor;
      run.plan.version=n<2?1:2;
      run.plan.text="Rename TokenCache to SessionCache."+(n<2?"":" Keep a deprecated alias.");
      run.gates[0].reason=["Waiting for Security reviewer","Security reviewer asked for changes","Reviewing the revised plan"][n]??"Plan approved";
      if(n===6)run.handedOver.at=Math.floor(Date.now()/1000);
      window.__runChanged({lead});
    },{lead,n,harbor});
    await p.clock.runFor(600);
    await f.hold(frames);
  }
  await step(0,"Building is on hold until Security approves the plan.",10);
  await f.click(f.id("gate-line-toggle"));
  await f.move(875,190);
  await step(1,"**Security reviewer** asked for a change. Keep the old name working.",18);
  await step(2,"**Round 2** · I added a compatibility alias to the plan.",15);
  await step(3,"**Plan approved.** The Developer is renaming the cache.",15);
  await step(4,"**Developer** added the alias. All 41 tests pass. Waiting for review.",17);
  await step(5,"**Reviewer** approved the change.",12);
  await step(6,"Ready to use **SessionCache**. The old name works for one release.",2);
  await f.agent(`f.endTurn("${own}")`);
});
