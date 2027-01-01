// @vitest-environment jsdom
import { beforeEach, expect, it } from "vitest";
import { noteModel, recentModels } from "./recentModels";

beforeEach(() => localStorage.clear());

it("keeps the last four, the newest first, each once", () => {
  for (const model of ["a", "b", "c", "a", "d", "e"]) noteModel({ profile: "p", model });
  expect(recentModels().map((item) => item.model)).toEqual(["e", "d", "a", "c"]);
});

it("survives a damaged store", () => {
  localStorage.setItem("agion-recent-models", "{oops");
  expect(recentModels()).toEqual([]);
});
