import { describe, expect, it } from "vitest";
import type { ReviewAttempt } from "$lib/core";
import { attemptSignature, reviewLine } from "$lib/reviewAttempts";

const attempt = (over: Partial<ReviewAttempt> = {}): ReviewAttempt => ({ token:"a",lead:"lead",review:"r",role:"Reviewer",scope:{gate:1,on:"change",plan:null,folder:"/project",round:1},worktree:"/project",brief:"Read.",findings:"Evidence.",signature:{harness:"codex",model:"gpt-5.4",effort:"high",account:"Review",directory:"~/.codex-review"},choice:1,state:"active",resetsAt:null,reason:"Opus reached its usage limit",launch:null,...over });
describe("review attempt presentation",()=>{
  it("names the finishing identity and reason without changing the round",()=>{
    const a=attempt();
    expect(reviewLine([a])).toContain("Reviewing · gpt-5.4");
    expect(reviewLine([a])).toContain("Opus reached its usage limit");
    expect(attemptSignature(a)).toContain("Account: Review");
    expect(a.scope.round).toBe(1);
    expect(reviewLine([attempt({state:"completed"})])).toContain("Reviewed");
  });
  it("keeps exhausted reviews pending and distinguishes an unknown reset",()=>{
    expect(reviewLine([attempt({state:"limited"})])).toContain("Pending · All choices at limit · Reset time unknown");
    expect(reviewLine([attempt({state:"limited",resetsAt:4_000_000_000})])).toContain("Earliest reset");
    expect(reviewLine([attempt({state:"held"})])).toContain("Waiting for an allowed start");
    expect(reviewLine([])).toBeNull();
  });
});
