// @vitest-environment jsdom
import { beforeAll, beforeEach, expect, test, vi } from "vitest";
import { watchErrors } from "./journal";

const written: string[] = [];
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (_name: string, { text }: { text: string }) => {
    written.push(text);
    throw new Error("journal illisible");
  }),
}));

const fail = (error: unknown, message = "") =>
  window.dispatchEvent(new ErrorEvent("error", { error, message }));
const reject = (reason: unknown) =>
  window.dispatchEvent(Object.assign(new Event("unhandledrejection"), { reason }));

beforeAll(() => watchErrors());
beforeEach(() => {
  written.length = 0;
});

test("an error of the window goes to the journal once, with where it comes from", () => {
  const error = new TypeError("x is undefined");
  error.stack = "render@App.tsx:12";
  fail(error);
  fail(error);
  reject("Conversation introuvable");
  expect(written).toEqual([
    "TypeError: x is undefined\nrender@App.tsx:12",
    "Conversation introuvable",
  ]);
});

test("a notice about the layout is not an error, and a loop of errors stops", () => {
  fail(null, "ResizeObserver loop completed with undelivered notifications.");
  expect(written).toEqual([]);
  for (let count = 0; count < 50; count += 1) reject(`panne ${count}`);
  // Twenty for the window, two of them in the test above.
  expect(written).toHaveLength(18);
});
