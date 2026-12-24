import { expect, test } from "vitest";
import { remarksMessage, rowOf, type Remark } from "./remarks";

const remark: Remark = { id: 1, path: "a.ts", sign: "+", at: 3, line: "x()", text: "Renomme" };

test("a remark follows its line, and says when it is gone", () => {
  const lines = ["x()", "b", "c", "d", "x()", "e"];
  const rows = lines.map((_, at) => ({ sign: " ", at }));
  const text = ({ at }: { at: number }) => lines[at];
  expect(rowOf(remark, rows, text)).toBe(4);
  expect(rowOf({ ...remark, line: "gone" }, rows, text)).toBe(-1);
  // A removed line is not the same as one still there.
  expect(rowOf({ ...remark, sign: "-" }, rows, text)).toBe(-1);
});

test("the message quotes each line, whatever it holds", () => {
  const text = remarksMessage([
    { ...remark, line: "```js" },
    { ...remark, at: 0, sign: "-" },
  ]);
  expect(text.indexOf("ligne supprimée")).toBeLessThan(text.indexOf("ligne 4"));
  expect(text).toContain("````\n```js\n````\nRenomme");
});
