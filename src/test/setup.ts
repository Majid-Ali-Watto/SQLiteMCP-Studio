import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

afterEach(() => cleanup());

// jsdom has no layout engine and no ResizeObserver; the virtualized grid needs both.
class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver = ResizeObserverStub as unknown as typeof ResizeObserver;

// TanStack Virtual sizes its window from clientWidth/clientHeight (0 in jsdom, so nothing would render).
for (const [prop, value] of [
  ["clientHeight", 600],
  ["clientWidth", 900],
  ["offsetHeight", 600],
  ["offsetWidth", 900],
] as const) {
  Object.defineProperty(HTMLElement.prototype, prop, { configurable: true, value });
}
