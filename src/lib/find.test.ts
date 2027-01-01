// @vitest-environment jsdom
import { expect, test } from "vitest";
import { findRanges } from "./find";

const texts = (html: string, words: string) => {
  const root = document.createElement("div");
  root.innerHTML = html;
  return findRanges(root, words).map(String);
};

test("words are found whatever their accents, and across bold", () => {
  expect(texts("<p>Un <b>dé</b>tail, puis des DETAILS.</p>", "detail")).toEqual([
    "détail",
    "DETAIL",
  ]);
});

test("words of two paragraphs are not joined, and buttons are not read", () => {
  expect(texts("<p>bon</p><p>jour</p><button>bonjour</button>", "bonjour")).toEqual([]);
  expect(texts("<p>bon</p>", "")).toEqual([]);
});
