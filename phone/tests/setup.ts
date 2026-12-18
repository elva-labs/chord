import { webcrypto } from "node:crypto";
import "@testing-library/jest-dom/vitest";
import { vi } from "vitest";

// jsdom has no matchMedia, and the screen asks it what the system prefers.
if (!window.matchMedia) {
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    value: (query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }),
  });
}

Object.defineProperty(globalThis.crypto, "subtle", { configurable: true, value: webcrypto.subtle });
