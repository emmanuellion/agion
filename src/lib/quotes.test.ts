// @vitest-environment jsdom
import { expect, test } from "vitest";
import type { Message } from "./types";
import { excerpt, quoteOf, selectedIn, withQuotes } from "./quotes";

const message = (content: string): Message => ({
  id: "m",
  role: "assistant",
  content,
  created_at: 0,
});

test("a message is quoted whole, by its selected passage, or by its start when it is long", () => {
  expect(quoteOf(message(" Tout "))).toEqual({ id: "m", role: "assistant", text: "Tout" });
  expect(quoteOf(message("Tout"), "ou").text).toBe("ou");
  expect(quoteOf(message("a".repeat(9000))).text).toMatch(/^a{4000} \[…\]$/);
});

test("only a selection inside the message counts", () => {
  document.body.innerHTML = "<p id='a'>un passage</p><p id='b'>ailleurs</p>";
  const [a, b] = [document.getElementById("a")!, document.getElementById("b")!];
  window.getSelection()!.selectAllChildren(a);
  expect(selectedIn(a)).toBe("un passage");
  expect(selectedIn(b)).toBe("");
});

test("the same passage is not quoted twice", () => {
  const quote = quoteOf(message("Tout"));
  expect(withQuotes([quote], [quote, { ...quote, text: "ou" }])).toHaveLength(2);
});

test("an excerpt reads as text", () => {
  expect(excerpt("## Titre\n\n- **un** `deux`\n- [trois](https://x.fr)")).toBe(
    "Titre un deux trois",
  );
});
