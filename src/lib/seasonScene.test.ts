import { expect, test } from "vitest";
import { project, rgba } from "./seasonScene";

test("what is far is smaller and moves less with the camera", () => {
  const near = project({ x: 100, y: 0, z: 0 }, { x: 0, y: 0 }, 800, 600);
  const far = project({ x: 100, y: 0, z: 1 }, { x: 0, y: 0 }, 800, 600);
  expect(near.x).toBe(500);
  expect(far.x).toBeLessThan(near.x);
  expect(far.s).toBeLessThan(near.s);

  // The camera moves right: what is near slides left more than what is far.
  const movedNear = project({ x: 0, y: 0, z: 0 }, { x: 1, y: 0 }, 800, 600);
  const movedFar = project({ x: 0, y: 0, z: 1 }, { x: 1, y: 0 }, 800, 600);
  expect(movedNear.x).toBeLessThan(400);
  // What is far stays where it is: the camera barely moves it.
  expect(movedFar.x).toBe(400);
});

test("a CSS colour takes an alpha, whatever its notation", () => {
  expect(rgba("#fff", 0.5)).toBe("rgba(255, 255, 255, 0.5)");
  expect(rgba("#c6613f", 1)).toBe("rgba(198, 97, 63, 1)");
  expect(rgba("rgb(10, 20, 30)", 0.25)).toBe("rgba(10, 20, 30, 0.25)");
  expect(rgba("rgba(10, 20, 30, 0.4)", 0.5)).toBe("rgba(10, 20, 30, 0.5)");
  // Clamped, and an unknown notation is left as it is.
  expect(rgba("#000", 2)).toBe("rgba(0, 0, 0, 1)");
  expect(rgba("transparent", 0.5)).toBe("transparent");
});
