import { expect, it, vi } from "vitest";
import { bridge } from "$lib/mcpApp";

it("delivers the call once and refuses malformed, oversized and out-of-scope requests", () => {
  const send = vi.fn();
  const ask = vi.fn();
  const resize = vi.fn();
  const view = { html: "", tools: ["echo"], input: { x: 1 }, result: { content: [] } };
  const host = bridge(view, send, vi.fn(), resize, ask);
  const post = (method: string, params = {}, id?: number) =>
    host.receive({ jsonrpc: "2.0", method, params, id });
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
