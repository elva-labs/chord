import { expect, it, vi } from "vitest";
import { Conversation } from "$lib/conversation.svelte";
import { layEarlier } from "$lib/earlier";
import { going, resetGoingOn } from "$lib/goingOn.svelte";
import { adoptWorkflows } from "$lib/workflows.svelte";
import type { Session } from "$lib/sessions.svelte";
it("reads eight conversations at a time and prepends older pages on request", async () => {
 resetGoingOn();adoptWorkflows(undefined);
 for(let i=1;i<30;i++)going.lineage[`c${i}`]=`c${i-1}`;
 const reads:string[]=[];
 const w=window as unknown as {__CHORD_CORE__?:unknown}; const previous=w.__CHORD_CORE__;
 w.__CHORD_CORE__={ integratedHistory:async ({session}:{session:string})=>{ reads.push(session);return {items:[],cut:false};} };
 try {
  const conversation=new Conversation();
  await layEarlier({id:"c29",resumedFrom:"c29",project:"/p",agent:"claude-code",account:null,startIn:null} as Session,conversation,null);
  expect(reads).toHaveLength(8);
  expect(reads).not.toContain("c0");
  await conversation.earlierMore!();expect(reads).toHaveLength(16);
  await conversation.earlierMore!();expect(reads).toHaveLength(24);
  await conversation.earlierMore!();expect(reads).toHaveLength(30);
  expect(new Set(reads).size).toBe(30);expect(conversation.earlierMore).toBeNull();
 } finally {w.__CHORD_CORE__=previous;resetGoingOn();}
});

it("offers older pages only after the initial page has been laid", async () => {
 resetGoingOn();adoptWorkflows(undefined);
 for(let i=1;i<10;i++)going.lineage[`c${i}`]=`c${i-1}`;
 let release=()=>{};const held=new Promise<void>(resolve=>{release=resolve;});let reads=0;
 const w=window as unknown as {__CHORD_CORE__?:unknown};const previous=w.__CHORD_CORE__;
 w.__CHORD_CORE__={integratedHistory:async()=>{reads++;await held;return {items:[],cut:false};}};
 try {
  const conversation=new Conversation();
  const laid=layEarlier({id:"c9",resumedFrom:"c9",project:"/p",agent:"claude-code",account:null,startIn:null} as Session,conversation,null);
  await vi.waitFor(()=>expect(reads).toBe(7),{timeout:10000});
  expect(conversation.earlierMore).toBeNull();
  release();await laid;expect(conversation.earlierMore).not.toBeNull();
 } finally {release();w.__CHORD_CORE__=previous;resetGoingOn();}
});

it("keeps a page that could not be read at all, and says why", async () => {
 resetGoingOn();adoptWorkflows(undefined);
 for(let i=1;i<12;i++)going.lineage[`c${i}`]=`c${i-1}`;
 let away=false;
 const w=window as unknown as {__CHORD_CORE__?:unknown};const previous=w.__CHORD_CORE__;
 w.__CHORD_CORE__={integratedHistory:async()=>{if(away)throw new Error("the machine is away");return {items:[],cut:false};}};
 try {
  const conversation=new Conversation();
  await layEarlier({id:"c11",resumedFrom:"c11",project:"/p",agent:"claude-code",account:null,startIn:null} as Session,conversation,null);
  away=true;await conversation.earlierMore!();
  expect(conversation.earlierMoreWhy).toBe("the machine is away");
  expect(conversation.earlierMore).not.toBeNull();
  away=false;await conversation.earlierMore!();
  expect(conversation.earlierMoreWhy).toBeNull();
  expect(conversation.earlierMore).toBeNull();
 } finally {w.__CHORD_CORE__=previous;resetGoingOn();}
});

it("reads the remote tail and retries a changed cursor without duplicating the tail", async () => {
  resetGoingOn();
  adoptWorkflows(undefined);
  going.lineage.c2 = "c1";
  const reads: unknown[] = [];
  let changed = true;
  const w = window as unknown as { __CHORD_CORE__?: unknown };
  const previous = w.__CHORD_CORE__;
  w.__CHORD_CORE__ = {
    integratedHistory: async ({session, part}: {session: string; part: {before?: string}}) => {
      reads.push([session, part.before]);
      const tail = session === "c2" && !part.before;
      const id = tail ? "last" : session;
      return {
        items: [{at: 1, event: {type: "text", block: id, text: id, done: true, parent: null}}],
        cut: tail, part: {ids: [id], before: tail, missing: !!part.before && changed},
      };
    },
  };
  try {
    const thread = new Conversation();
    const row = {id:"c2", project:"chord://host/p", agent:"claude-code", account:null, startIn:null} as Session;
    await layEarlier(row, thread, null, undefined, true, null, {login: Promise.resolve()});
    expect(reads).toEqual([["c2", undefined]]);
    expect(thread.earlierCut).toBe(false);
    await thread.earlierMore!();
    expect(thread.earlierMoreWhy).toContain("changed");
    expect(thread.entries).toHaveLength(1);
    changed = false;
    await thread.earlierMore!();
    await thread.earlierMore!();
    expect(thread.earlierMore).toBeNull();
    expect(reads.slice(1)).toEqual([["c2", "last"], ["c2", "last"], ["c1", undefined]]);
  } finally {
    w.__CHORD_CORE__ = previous;
    resetGoingOn();
  }
});
