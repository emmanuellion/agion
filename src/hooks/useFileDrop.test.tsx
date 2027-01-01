// @vitest-environment jsdom
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { isDraggingFiles, useFileDrop } from "./useFileDrop";

let send: (event: { payload: object }) => void;
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: async (callback: typeof send) => {
      send = callback;
      return () => {};
    },
  }),
}));

const onDrop = vi.fn();
const onHold = vi.fn();
let under: Element | null;

function Host() {
  const over = useFileDrop(onDrop, onHold);
  return (
    <>
      <output>{String(over)}</output>
      <button data-row="b">
        <span>Budget</span>
      </button>
      <button data-row="c" />
      <main data-session="a" />
    </>
  );
}
const drag = (type: string, selector: string | null, paths = ["/f.png"]) => {
  under = selector ? document.querySelector(selector) : null;
  act(() => send({ payload: { type, paths, position: { x: 10, y: 10 } } }));
};
const wait = (ms: number) => act(() => void vi.advanceTimersByTime(ms));
const over = () => document.querySelector("output")!.textContent;

beforeEach(async () => {
  vi.useFakeTimers();
  onDrop.mockClear();
  onHold.mockClear();
  document.elementFromPoint = () => under;
  render(<Host />);
  await act(async () => {});
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

test("files held over a conversation of the list open it once, not those passed over", () => {
  expect(isDraggingFiles()).toBe(false);
  drag("enter", "main");
  wait(1000);
  expect(isDraggingFiles()).toBe(true);
  expect(onHold).not.toHaveBeenCalled();

  drag("over", '[data-row="c"]');
  wait(200);
  drag("over", '[data-row="b"] span');
  expect(over()).toBe("b");
  wait(300);
  expect(onHold).not.toHaveBeenCalled();
  drag("over", '[data-row="b"]');
  wait(100);
  expect(onHold.mock.calls).toEqual([["b"]]);
  wait(2000);
  expect(onHold).toHaveBeenCalledTimes(1);

  drag("drop", "main");
  expect(onDrop).toHaveBeenCalledWith(["/f.png"], "a");
  expect(over()).toBe("false");
  expect(isDraggingFiles()).toBe(false);
});

test("leaving in time opens nothing, and a drop on the list goes to that conversation", () => {
  drag("enter", '[data-row="b"]');
  drag("leave", null);
  wait(1000);
  expect(onHold).not.toHaveBeenCalled();
  drag("enter", '[data-row="c"]');
  drag("drop", '[data-row="c"]');
  wait(1000);
  expect(onDrop).toHaveBeenCalledWith(["/f.png"], "c");
  expect(onHold).not.toHaveBeenCalled();
});

test("a dragged text opens nothing", () => {
  drag("enter", '[data-row="b"]', []);
  drag("over", '[data-row="b"]');
  wait(1000);
  expect(onHold).not.toHaveBeenCalled();
  expect(over()).toBe("false");
});
