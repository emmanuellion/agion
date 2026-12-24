// @ts-expect-error The types of Node are not installed.
import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { PALETTES, accentFor, contrast, COLORS } from "../lib/look";

const css: string = readFileSync("src/styles/tokens.css", "utf8");

/** The colours a rule sets, found by one of its selectors. */
function colors(selector: string): Record<string, string> {
  const rule = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].find(([, selectors]) =>
    selectors
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .split(",")
      .some((one) => one.trim() === selector),
  );
  if (!rule) throw new Error(`no rule for ${selector}`);
  return Object.fromEntries(
    [...rule[2].matchAll(/--([\w-]+): (#[0-9a-f]{6});/g)].map(([, name, value]) => [name, value]),
  );
}

const looks = PALETTES.flatMap(({ id }) => [
  { id, dark: false, own: colors(`[data-palette="${id}"]`), shared: colors(":root") },
  {
    id,
    dark: true,
    own: colors(`[data-theme="dark"] [data-palette="${id}"]`),
    shared: colors('[data-theme="dark"]'),
  },
]);

test.each(looks)("$id (dark: $dark) reads well on all its backgrounds", ({ dark, own, shared }) => {
  // What a palette forgets would come from the other theme.
  const names = Object.keys(colors('[data-palette="encre"]'));
  expect(Object.keys(own)).toEqual(expect.arrayContaining(names));

  const c = { ...shared, ...own };
  const texts = ["text", "text-2", "text-3", "accent", "blue", "violet", "ok", "warn", "danger"];
  for (const text of texts) {
    for (const back of ["bg", "bg-side", "bg-raised", "surface"]) {
      const least = text === "accent" ? 4.2 : 4.5;
      expect(contrast(c[text], c[back]), `${text} / ${back}`).toBeGreaterThanOrEqual(least);
    }
    expect(contrast(c[text], c["surface-strong"]), `${text} / strong`).toBeGreaterThanOrEqual(3.5);
  }
  const pairs = [
    ["accent-text", "accent"],
    ["bg", "danger"],
    ["text", "accent-soft"],
    ["danger", "danger-soft"],
    ["text-3", "added"],
    ["text-3", "removed"],
  ];
  for (const [text, back] of pairs) {
    expect(contrast(c[text], c[back]), `${text} / ${back}`).toBeGreaterThanOrEqual(4.5);
  }
  expect(contrast(c.accent, c["accent-soft"])).toBeGreaterThanOrEqual(3.5);

  // Neighbouring shades: apart, without a hard step.
  const steps = dark
    ? ["bg-side", "bg", "bg-raised", "surface", "surface-strong"]
    : ["bg-raised", "bg", "bg-side", "surface", "surface-strong"];
  for (let at = 1; at < steps.length; at += 1) {
    const step = contrast(c[steps[at - 1]], c[steps[at]]);
    expect(step, `${steps[at - 1]} / ${steps[at]}`).toBeGreaterThanOrEqual(1.05);
    expect(step, `${steps[at - 1]} / ${steps[at]}`).toBeLessThanOrEqual(1.25);
  }
  for (const back of ["bg", "bg-side", "bg-raised", "surface"]) {
    expect(contrast(c.line, c[back]), `line / ${back}`).toBeGreaterThanOrEqual(1.15);
  }
  // A colour of the user is adjusted against the surface of Sable: it must do for all.
  for (const [, color] of COLORS) {
    expect(contrast(accentFor(color, dark).accent, c.surface)).toBeGreaterThanOrEqual(2.9);
  }
});
