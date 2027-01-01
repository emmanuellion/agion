// @vitest-environment jsdom
import { beforeEach, expect, test } from "vitest";
import { orphanText, storeDrafts, storedDrafts } from "./drafts";

beforeEach(() => localStorage.clear());

test("drafts come back after a restart, without the empty ones", () => {
  storeDrafts({ texts: { a: "à finir", b: "" }, files: { a: [] } });
  expect(storedDrafts()).toEqual({ texts: { a: "à finir" }, files: {} });
});

test("a broken storage gives no draft instead of an error", () => {
  localStorage.setItem("agion-drafts", "{");
  expect(storedDrafts()).toEqual({ texts: {}, files: {} });
});

test("the text of a conversation that was never saved is given back", () => {
  expect(orphanText({ a: "connue", z: "perdue", y: "  " }, ["a"])).toBe("perdue");
  expect(orphanText({ a: "connue" }, ["a"])).toBeNull();
});
