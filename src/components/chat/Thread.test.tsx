// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { Thread } from "./Thread";

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const thread = (reasoning: string, content = "", activity: string | null = null) => (
  <Thread
    sessionId="s"
    messages={[]}
    live={{ reasoning, content }}
    running
    activity={activity}
    error={null}
    empty={null}
    onOpenPath={() => {}}
    onRegenerate={() => {}}
    onDismissError={() => {}}
  />
);
const word = () => document.querySelector(".activity__text")?.textContent;

test("the word shown while waiting changes, and gives way to a real activity or the answer", () => {
  const { rerender } = render(thread(""));
  for (let turn = 0; turn < 20; turn++) {
    const before = word();
    expect(before).toBeTruthy();
    act(() => void vi.advanceTimersByTime(4000));
    expect(word()).not.toBe(before);
  }
  rerender(thread("", "", "Recharge le model local"));
  expect(word()).toBe("Recharge le model local");
  rerender(thread("", "Bonjour"));
  expect(word()).toBeUndefined();
});

test("the reasoning follows what is being written, until the user scrolls up", () => {
  const { rerender } = render(thread("un"));
  const box = screen.getByText("un");
  let height = 1000;
  Object.defineProperty(box, "scrollHeight", { get: () => height });
  Object.defineProperty(box, "clientHeight", { value: 260 });
  rerender(thread("un deux"));
  expect(box.scrollTop).toBe(1000);

  box.scrollTop = 100;
  fireEvent.scroll(box);
  height = 1200;
  rerender(thread("un deux trois"));
  expect(box.scrollTop).toBe(100);

  box.scrollTop = 940;
  fireEvent.scroll(box);
  height = 1400;
  rerender(thread("un deux trois quatre"));
  expect(box.scrollTop).toBe(1400);
});

test("a message of the user can be gone back to, once the agent has stopped", () => {
  const onRewind = vi.fn();
  const message = { id: "m", role: "user" as const, content: "Bonjour", created_at: 1 };
  const at = (running: boolean) => (
    <Thread
      {...thread("").props}
      messages={[message]}
      live={null}
      running={running}
      onRewind={onRewind}
    />
  );
  const { rerender } = render(at(true));
  expect(screen.queryByRole("button", { name: "Revenir ici" })).toBeNull();
  rerender(at(false));
  fireEvent.click(screen.getByRole("button", { name: "Revenir ici" }));
  expect(onRewind).toHaveBeenCalledWith(message);
});
