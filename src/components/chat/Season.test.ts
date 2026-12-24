import { expect, test } from "vitest";
import { seasonOf } from "./Season";

test("the season follows the month", () => {
  expect(seasonOf(new Date(2026, 11, 23))).toBe("winter");
  expect(seasonOf(new Date(2026, 0, 15))).toBe("winter");
  expect(seasonOf(new Date(2026, 1, 28))).toBe("winter");
  expect(seasonOf(new Date(2026, 2, 20))).toBe("spring");
  expect(seasonOf(new Date(2026, 4, 31))).toBe("spring");
  expect(seasonOf(new Date(2026, 5, 21))).toBe("summer");
  expect(seasonOf(new Date(2026, 7, 31))).toBe("summer");
  expect(seasonOf(new Date(2026, 8, 22))).toBe("autumn");
  expect(seasonOf(new Date(2026, 10, 30))).toBe("autumn");
});
