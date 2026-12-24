import { expect, test } from "vitest";
import { diffLines, highlightLines, languageOf, linesOf } from "./lines";

test("a file is coloured by its language, line by line", () => {
  expect(languageOf("src\\App.tsx")).toBe("tsx");
  expect(languageOf("C:/x/Dockerfile")).toBe("dockerfile");
  expect(languageOf("notes")).toBeNull();
  expect(languageOf("photo.inconnu")).toBeNull();

  const [first, second, third] = highlightLines(linesOf("/* un\r\ndeux */\nlet a = '<b>';"), "js");
  expect(first).toBe('<span class="hljs-comment">/* un</span>');
  expect(second).toBe('<span class="hljs-comment">deux */</span>');
  expect(third).toContain("&lt;b&gt;");
});

test("the changed lines are told from the others", () => {
  const show = (before: string, after: string) => {
    const [old, now] = [before.split(""), after.split("")];
    return diffLines(old, now).map(({ sign, at }) => sign + (sign === "-" ? old : now)[at]);
  };
  expect(show("abcd", "abcd")).toEqual([" a", " b", " c", " d"]);
  expect(show("abcde", "axcye")).toEqual([" a", "-b", "+x", " c", "-d", "+y", " e"]);
  expect(show("aa", "aaa")).toEqual([" a", " a", "+a"]);
  expect(show("ab", "")).toEqual(["-a", "-b"]);
});

test("a very large change stays quick and complete", () => {
  const old = Array.from({ length: 3000 }, (_, i) => `a${i}`);
  const now = Array.from({ length: 3000 }, (_, i) => `b${i}`);
  expect(diffLines(old, now)).toHaveLength(6000);
});
