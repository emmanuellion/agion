import { expect, test } from "vitest";
import { normalizeMath } from "./math";

test("the ways models write a formula become one", () => {
  expect(normalizeMath("Avec $x^2$ et \\(y\\).")).toBe("Avec $$x^2$$ et $$y$$.");
  expect(normalizeMath("Donc :\n\n\\[\na = b\n\\]\n\nfin")).toBe("Donc :\n\n$$\na = b\n$$\n\nfin");
  expect(normalizeMath("  $$E = mc^2$$")).toBe("  $$\n  E = mc^2\n  $$");
  expect(normalizeMath("$$\na\n$$")).toBe("$$\na\n$$");
});

test("prices, variables and code are left alone", () => {
  for (const text of [
    "De $5 à $10 par mois, US$5/US$6.",
    "$HOME/$PATH",
    "`$x$` et ``\\(a\\)``",
    "```sh\necho $a$ \\[ b \\]\n```",
    "```sh\necho $a$",
    "Un prix de \\$5 et \\$6",
  ]) {
    expect(normalizeMath(text)).toBe(text);
  }
});
