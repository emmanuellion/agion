import { expect, test } from "vitest";
import { placeBeside, resized, without } from "./splits";

test("a conversation joins those on screen, where it is dropped", () => {
  expect(placeBeside([], ["a"], "b", 1)).toEqual([["a", "b"]]);
  expect(placeBeside([], ["a"], "b", 0)).toEqual([["b", "a"]]);
  expect(placeBeside([["a", "b"]], ["a", "b"], "c", 1)).toEqual([["a", "c", "b"]]);
  expect(placeBeside([["a", "b", "c"]], ["a", "b", "c"], "d", 3)).toEqual([["a", "b", "c", "d"]]);
  // Alone with itself: nothing to put beside it.
  expect(placeBeside([], ["a"], "a", 0)).toEqual([]);
});

test("one already on screen moves, or stays when dropped where it was", () => {
  const splits = [["a", "b", "c"]];
  expect(placeBeside(splits, ["a", "b", "c"], "a", 3)).toEqual([["b", "c", "a"]]);
  expect(placeBeside(splits, ["a", "b", "c"], "c", 1)).toEqual([["a", "c", "b"]]);
  expect(placeBeside(splits, ["a", "b", "c"], "b", 1)).toBe(splits);
  expect(placeBeside(splits, ["a", "b", "c"], "b", 2)).toBe(splits);
});

test("a conversation leaves the group it was in, which goes on without it", () => {
  const splits = [
    ["b", "x"],
    ["y", "z", "c"],
  ];
  expect(placeBeside(splits, ["a"], "c", 1)).toEqual([
    ["b", "x"],
    ["y", "z"],
    ["a", "c"],
  ]);
  // Two conversations less one: no group any more.
  expect(without(splits, (id) => id === "b")).toEqual([["y", "z", "c"]]);
});

test("moving an edge takes the room from the closest ones, down to their least width", () => {
  const to = (...args: Parameters<typeof resized>) => resized(...args).widths;
  expect(resized([500, 500], 0, 100, 1000)).toEqual({ widths: [600, 400], scrolls: false });
  // Back at its start, or moved only up or down: this looped for ever and froze the app.
  expect(resized([500, 500], 0, 0, 1000)).toEqual({ widths: [500, 500], scrolls: false });
  expect(resized([400, 300, 300], 1, -0, 1000).widths).toEqual([400, 300, 300]);
  expect(to([500, 500], 0, -100, 1000)).toEqual([400, 600]);
  expect(to([500, 500], 0, -400, 1000)).toEqual([340, 660]);
  // Nothing is pushed out of the window while all of them fit.
  expect(to([500, 500], 0, 400, 1000)).toEqual([660, 340]);
  expect(to([400, 400, 400], 0, 100, 1200)).toEqual([500, 340, 360]);
  expect(to([400, 400, 400], 1, -100, 1200)).toEqual([360, 340, 500]);
});

test("in a window too small for all of them, the row gets wider, and shorter again", () => {
  const wide = resized([340, 340, 340], 0, 200, 1000);
  expect(wide).toEqual({ widths: [540, 340, 340], scrolls: true });
  expect(resized(wide.widths, 0, -200, 1000).widths).toEqual([340, 340, 340]);
});
