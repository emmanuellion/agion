// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { expect, test } from "vitest";
import { createLiveFeed, useLive } from "./liveFeed";

test("a reader hears its own conversation only, and only what it takes from it", () => {
  const feed = createLiveFeed();
  let draws = 0;
  const { result, rerender, unmount } = renderHook(
    ({ id }) => {
      draws += 1;
      return useLive(feed, id, (turn) => Boolean(turn?.content));
    },
    { initialProps: { id: "a" } },
  );
  const write = (id: string, content: string | null) =>
    act(() => feed.write(id, content === null ? null : { content, reasoning: "" }));
  write("b", "ailleurs");
  expect([result.current, draws]).toEqual([false, 1]);
  write("a", "un");
  write("a", "un deux");
  expect([result.current, draws]).toEqual([true, 2]);
  write("a", null);
  expect(result.current).toBe(false);
  rerender({ id: "b" });
  expect(result.current).toBe(true);
  unmount();
  draws = 0;
  write("b", null);
  expect(draws).toBe(0);
});
