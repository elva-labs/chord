import { expect, it, vi } from "vitest";
import { AppFrames, appDocument, appMessage, appServerName, bridge } from "$lib/mcpApp";

it("delivers the call once and refuses malformed, oversized and out-of-scope requests", () => {
  const send = vi.fn();
  const ask = vi.fn();
  const resize = vi.fn();
  const view = { html: "", tools: ["echo"], input: { x: 1 }, result: { content: [] } };
  const host = bridge(view, send, vi.fn(), resize, ask);
  const post = (method: string, params = {}, id?: number) =>
    host.receive({ jsonrpc: "2.0", method, params, ...(id === undefined ? {} : { id }) });
  const call = (args: object) => post("tools/call", { name: "echo", arguments: args }, 2);
  call({});
  post("ui/notifications/initialized");
  expect(ask).not.toHaveBeenCalled();
  expect(send).toHaveBeenCalledTimes(1);
  post("ui/initialize", { appInfo: { name: "test", version: "1" }, appCapabilities: {}, protocolVersion: "2026-01-26" }, 1);
  expect(send.mock.lastCall?.[0].result.hostCapabilities).toEqual({ serverTools: {} });
  post("ui/notifications/initialized");
  post("ui/notifications/initialized");
  expect(send.mock.calls.slice(2).map(([m]) => m.params)).toEqual([{ arguments: view.input }, view.result]);
  post("ui/notifications/size-changed", { height: 90000 });
  expect(resize).toHaveBeenCalledWith(600);
  post("tools/call", { name: "other" }, 2);
  post("ui/open-link", { url: "https://example.com" }, 3);
  call({ x: "x".repeat(17000) });
  const cycle = {};
  call(Object.assign(cycle, { cycle }));
  expect(ask).not.toHaveBeenCalled();
  call({ x: 1 });
  call({ x: 2 });
  expect(ask).toHaveBeenCalledTimes(1);
  host.close();
  host.finish({ content: [] });
  call({});
  expect(send.mock.lastCall?.[0].method).toBe("ui/resource-teardown");
  expect(ask).toHaveBeenCalledTimes(1);
});

it("bounds and validates child messages before the relay forwards them", () => {
  const request = (arguments_: unknown) => ({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "echo", arguments: arguments_ } });
  expect(appMessage(request({ text: "hello" }))).toBe(true);
  for (const value of ["x".repeat(16000), new Uint8Array(100), { invalid: undefined }, { invalid: NaN }])
    expect(appMessage(request({ value }))).toBe(false);
  const cycle = {}; Object.assign(cycle, { cycle });
  expect(appMessage(request(cycle))).toBe(false);
  expect(appMessage({ jsonrpc: "2.0", id: 2, method: "ui/open-link", params: {} })).toBe(false);
});

it("bounds server labels and exposes control codes without changing routing names", () => {
  const name = "demo\n\t\u202e" + "x".repeat(400);
  expect(appServerName(name)).toContain("⟨U+000A⟩⟨U+0009⟩⟨U+202E⟩");
  expect(appServerName(name).length).toBeLessThanOrEqual(81);
  expect(appServerName(name, Infinity)).toContain("x".repeat(400));
  expect(name).toContain("\u202e");
});

it("keeps at most three views, counting views even when they share a row", () => {
  const pool = new AppFrames();
  const frames = pool.thread();
  const other = pool.thread();
  const first = vi.fn(() => release());
  const release = frames.keep("one", first)!;
  const second = frames.keep("two", vi.fn())!;
  frames.keep("two", vi.fn());
  expect(first).not.toHaveBeenCalled();
  expect(other.keep("one", vi.fn(), true)).toBeUndefined();
  expect(first).not.toHaveBeenCalled();
  other.keep("one", vi.fn());
  expect(first).toHaveBeenCalledOnce();
  second();
  expect(frames.rows()).toEqual(new Set(["two"]));
});

it("leaves app scripts and their directive prologues intact", () => {
  const html = '<button onclick="choose()">Choose</button><script>"use strict"; function choose() {}</script>';
  const page = new DOMParser().parseFromString(appDocument(html), "text/html");
  expect(page.querySelector("iframe")!.srcdoc.endsWith(html)).toBe(true);
});

it("restricts WebRTC and DNS prefetching in both app documents", () => {
  const page = new DOMParser().parseFromString(appDocument("<p>App</p>"), "text/html");
  const inner = new DOMParser().parseFromString(page.querySelector("iframe")!.srcdoc, "text/html");
  for (const doc of [page, inner]) {
    expect(doc.querySelector('meta[http-equiv="Content-Security-Policy"]')?.getAttribute("content")).toContain("webrtc 'block'");
    expect(doc.querySelector('meta[http-equiv="x-dns-prefetch-control"]')?.getAttribute("content")).toBe("off");
  }
});
