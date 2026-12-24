import { expect, test } from "vitest";
import { COLORS, accentFor, contrast } from "./look";

test("any colour stays readable, in light and in dark", () => {
  const picked = [...COLORS.map(([, value]) => value), "#ffffff", "#000000", "#ffff00", "#393835"];
  for (const color of picked) {
    for (const dark of [false, true]) {
      const { accent, text } = accentFor(color, dark);
      expect(accent).toMatch(/^#[0-9a-f]{6}$/);
      expect(contrast(accent, dark ? "#393835" : "#ebeae2")).toBeGreaterThanOrEqual(3);
      expect(contrast(accent, text)).toBeGreaterThanOrEqual(4);
    }
  }
  // Already readable: left as picked.
  expect(accentFor("#8b5fd0", false).accent).toBe("#8b5fd0");
});
