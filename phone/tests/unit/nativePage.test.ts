import { expect, it, vi } from "vitest";
import ipc from "../../src-tauri/src/android_ipc.js?raw";
import { pageMessages } from "../../src/nativePage";

it("installs the Android invoke key only in the main document, including channel fetch", () => {
  const install = new Function("window", ipc.replace("__INVOKE_KEY__", '"proof"'));
  const postMessage = vi.fn();
  const top = { __TAURI_INTERNALS__: {} as { postMessage(message: object): void }, ipc: {postMessage} };
  Object.assign(top, {top});
  const child = {top, __TAURI_INTERNALS__: {}, ipc: {postMessage}};
  install(child);
  expect(child.__TAURI_INTERNALS__).not.toHaveProperty("postMessage");
  install(top);
  top.__TAURI_INTERNALS__.postMessage({cmd:"plugin:__TAURI_CHANNEL__|fetch",payload:{id:5}});
  expect(JSON.parse(postMessage.mock.calls[0][0])).toMatchObject({
    cmd:"plugin:__TAURI_CHANNEL__|fetch",__TAURI_INVOKE_KEY__:"proof",payload:{id:5},
  });
});

it("bounds file reads and rejects malformed gestures from a page", () => {
  const ask = vi.fn(), swipe = vi.fn(), miss = vi.fn();
  const receive = pageMessages({ask}, swipe, miss);
  const send = (data: unknown) => receive(new MessageEvent("message",{data}));
  for (const data of [null, {url:5}, {dx:NaN,dy:0,end:true}, {dx:0,dy:0,end:1},
    {dx:screen.width*2+1,dy:0,end:true}, {url:"x".repeat(3073),sheet:""},
    {url:"x",sheet:"a".repeat(1025)}]) send(data);
  expect(ask).not.toHaveBeenCalled();
  expect(swipe).not.toHaveBeenCalled();
  send({dx:0,dy:0,end:true});
  expect(swipe).toHaveBeenCalledWith(0,0,true);
  for (let i=0;i<129;i++) send({url:"x",sheet:""});
  expect(ask).toHaveBeenCalledTimes(128);
  expect(miss).toHaveBeenCalledTimes(3);
});

it("caps bursts and restores the allowance over time", () => {
  const clock = vi.spyOn(performance,"now").mockReturnValue(0);
  try {
    const miss = vi.fn();
    const receive = pageMessages({ask:vi.fn()},vi.fn(),miss);
    const message = new MessageEvent("message",{data:{miss:true}});
    for (let i=0;i<300;i++) receive(message);
    expect(miss).toHaveBeenCalledTimes(240);
    clock.mockReturnValue(1000);
    for (let i=0;i<150;i++) receive(message);
    expect(miss).toHaveBeenCalledTimes(360);
  } finally { clock.mockRestore(); }
});

it("lets a file and the end of a swipe through after a long scroll", () => {
  const clock = vi.spyOn(performance,"now").mockReturnValue(0);
  try {
    const ask = vi.fn(), swipe = vi.fn(), moved = vi.fn();
    const receive = pageMessages({ask}, swipe, vi.fn(), vi.fn(), moved);
    const send = (data: unknown) => receive(new MessageEvent("message",{data}));
    for (let i=0;i<1000;i++) send({position:{x:0,y:i+0.4,scale:1}});
    for (const y of [NaN, 1e9, "4"]) send({position:{x:0,y,scale:1}});
    send({position:{x:0,y:0,scale:9}});
    expect(moved).toHaveBeenCalledTimes(1000);
    expect(moved).toHaveBeenLastCalledWith({x:0,y:999,scale:1});
    send({url:"map.png",sheet:""});
    send({dx:0,dy:0,end:true});
    expect(ask).toHaveBeenCalledOnce();
    expect(swipe).toHaveBeenCalledOnce();
  } finally { clock.mockRestore(); }
});

it("marks only visible pages and stops tracking visibility on close", async () => {
  const {markPage} = await import("../../src/nativePage");
  const hidden = vi.spyOn(document,"hidden","get").mockReturnValue(false);
  const close = markPage("visible",false)!;
  const show = (value: boolean) => {
    hidden.mockReturnValue(!value);
    document.dispatchEvent(new Event("visibilitychange"));
    return localStorage.getItem("chord.running-page");
  };
  try {
    expect(show(false)).toBeNull();
    expect(show(true)).toBe("visible");
    close();
    expect(show(true)).toBeNull();
  } finally { close(); hidden.mockRestore(); }
});

it("drops speculative links and nested documents before parsing a static page in a frame", async () => {
  const {staticPage} = await import("../../src/nativePage");
  const html = staticPage(`<LINK REL="dns-prefetch" href="//hint.invalid">
    <link href="x" rel=preload><link rel=prefetch><link rel=preconnect>
    <iframe srcdoc="&lt;link rel=preconnect&gt;"></iframe><p>Readable</p>`);
  expect(html).not.toMatch(/<link|<iframe/i);
  expect(html).toContain("Readable");
});

it("keeps embedded pictures and removes active content from thumbnails", async () => {
  const {pageThumbnail} = await import("../../src/nativePage");
  const src = "data:image/png;base64,abcd";
  const result = pageThumbnail(`<meta http-equiv="refresh" content="0;url=https://invalid.example">
    <link rel="preconnect"><iframe></iframe><script>paint()</script><img src="local.png">
    <img src="${src}" srcset="map.png" autofocus><style>img{width:50%}</style>`);
  expect(result?.frame).toContain(src);
  expect(result?.frame).toContain("script-src 'none'");
  expect(result?.frame).not.toMatch(/refresh|<link|<iframe|<script|local.png|srcset|autofocus/);
  expect(pageThumbnail(`<video poster="${src}"></video>`)).toEqual({poster:src});
  expect(pageThumbnail('<title>Title</title><canvas></canvas><script>draw()</script>')).toBeNull();
});

it("keeps a page's layout in its still, with films as posters and nothing running", async () => {
  const {pageStill} = await import("../../src/nativePage");
  const src = "data:image/png;base64,abcd";
  const still = pageStill(`<!DOCTYPE html><html class="dark" data-x="a>b"><head><title>T</title><style>video{width:100%}</style></head>
    <body class="film"><video controls autoplay poster="${src}" src="data:video/mp4;base64,AA"><source src="b.mp4"></video><script>play()</script></body></html>`)!;
  expect(still).toMatch(/^<!DOCTYPE html><html class="dark" data-x="a>b">/);
  expect(still).toContain("video{width:100%}");
  expect(still).toContain('<body class="film">');
  expect(still).toContain(`poster="${src}"`);
  expect(still).not.toMatch(/<script|<source|controls|autoplay|data:video/);
  expect(pageStill("<canvas></canvas><script>draw()</script>")).toBeNull();
  expect(pageStill("<p>Words</p>")).toContain("Words");
});

it("a player id cannot be reused after a release or credited twice",()=>{
  const player=vi.fn();
  const receive=pageMessages({ask:vi.fn(),player},vi.fn(),vi.fn());
  for (const data of [{player:2,url:"bell.wav"},{player:2,cancel:true,size:1e9},
      {player:2,url:"another.wav"},{player:2,cancel:true},{player:5,cancel:true}])
    receive(new MessageEvent("message",{data}));
  expect(player.mock.calls).toEqual([[2,"bell.wav"],[2,null]]);
});

it("waits for the sandbox child before inspecting its window", async () => {
  const {startPage} = await import("../../src/nativePage");
  const child = vi.fn();
  const contentWindow = Object.defineProperty({length:0},"0",{get:child});
  const frame = {contentWindow,sandbox:{add:vi.fn()}} as unknown as HTMLIFrameElement;
  const connect = vi.fn();
  const stop = startPage(frame,"",connect);
  try {
    window.dispatchEvent(new MessageEvent("message",{origin:"null",data:"chord-page",ports:[{} as MessagePort]}));
    expect(child).not.toHaveBeenCalled();
    expect(connect).not.toHaveBeenCalled();
  } finally { stop(); }
});
