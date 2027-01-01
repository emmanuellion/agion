// @vitest-environment jsdom
import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { markdownPieces } from "../../lib/markdownPieces";
import { Markdown } from "./Markdown";

const parses = vi.hoisted(() => ({ count: 0 }));
vi.mock("react-markdown", async (original) => {
  const real = await original<typeof import("react-markdown")>();
  return {
    ...real,
    default: (props: Parameters<typeof real.default>[0]) => {
      parses.count += 1;
      return real.default(props);
    },
  };
});
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));
afterEach(cleanup);

/** What answers are made of, and what makes the cutting hard. */
const BLOCKS = [
  "Un paragraphe avec du **gras**, `du code` et src/lib/math.ts.",
  "**Titre en gras** puis du texte\nsur deux lignes",
  "## Titre",
  "Titre souligné\n---",
  "- un\n- deux",
  "- un\n\n- deux\n\n  suite de deux",
  "1. un\n\n   ```sh\n   ls\n\n   pwd\n   ```\n\n2. deux",
  "- ```\n  code\n\n  code\n  ```",
  "- a\n  ```\n  jamais fermé",
  "- a\n\n  ```\n  bon\n     ```",
  "```ts\nconst a = 1;\n\nconst b = 2;\n```",
  "````md\n```\n\nPas la fin\n```\n````",
  "~~~\nun\n\n```\n\nDeux\n~~~",
  " ```\n code\n\nCode aussi\n ```",
  "```\njamais fermé\n\nEncore du code",
  "```une``` ligne",
  "    code en retrait\n\n    encore\n    ```",
  "> citation\nligne paresseuse",
  "> ```\n> code\n\n> suite",
  "> - liste\n>\n>   suite",
  "| a | b |\n|---|---|\n| 1 | 2 |",
  "$$\nx = 1\n\ny = 2\n$$",
  "\\[ x^2 \\]",
  "\\[\nx\n\ny\n\\]",
  "Prix : 5$ et 10 $, puis $x$ et \\(y\n\nz\\).",
  "- $$\n  x\n  $$",
  "***",
  "Une `ouverture sans fin",
  "\\",
  "a  \nb\\\nc",
  "[lien](https://a.b) et https://c.d",
  "![photo](https://a.b/c.png)",
  "* * *",
  "\tretrait",
  "Fin :",
];
const SPECIAL = [
  "Voir [a] et [^1].\n\nSuite.\n\n[a]: https://a.b\n\n[^1]: note",
  "<div>\n```\n\nTexte\n\n</div>\n\nFin",
  "<!-- un\n\nDeux -->\n\nTrois",
  "Un\r\n\r\nDeux\r\n",
  // Found by another reader: what looks empty to JavaScript is text to Markdown.
  "a\n\u00a0\nB",
  "- a\n\u00a0\nB",
  "1. un\n\u00a0\nsuite",
  "a\n\u3000\n## Titre",
  "a\n\ufeff\nB",
  "```\na\n```\u00a0\n\nb\n\nc",
  "$$\nx\n$$\u00a0\n\ny\n\nz",
  "$$ x $ y\n\na\n\n$$",
  "\\(x$ y\\)\n\na",
  "$$\nx\n\n$$$\n\na",
  "$$a = 5\\$\n\nb = 6$$",
  "\u00a0```\na\n\nb\n```",
];

function same(text: string) {
  // Nothing here is drawn otherwise while live: the whole reading is the reference.
  const live = render(<Markdown live>{text}</Markdown>);
  const whole = render(<Markdown>{text}</Markdown>);
  const [got, wanted] = [live.container.innerHTML, whole.container.innerHTML];
  live.unmount();
  whole.unmount();
  if (got !== wanted) expect({ text, got }).toEqual({ text, got: wanted });
}

test("an answer being written shows as the whole text would, at every letter", () => {
  for (const text of [
    ...SPECIAL,
    BLOCKS.slice(0, 7).join("\n\n"),
    BLOCKS.slice(9, 13).join("\n\n"),
  ])
    for (let end = 1; end <= text.length; end += 1) same(text.slice(0, end));
});

test("any block after any other, then a paragraph, shows the same", () => {
  for (const first of BLOCKS)
    for (const second of BLOCKS)
      for (const gap of ["\n", "\n\n"])
        same(`${first}${gap}${second}\n\nUn paragraphe.\n\n${first}\n\n## Fin\n\nVoilà.`);
}, 60_000);

test("only the end of an answer is read again", () => {
  const start = Array.from({ length: 50 }, (_, index) => `Paragraphe ${index}.`).join("\n\n");
  expect(markdownPieces(start)).toHaveLength(50);
  const { rerender } = render(<Markdown live>{start}</Markdown>);
  parses.count = 0;
  for (const more of [" Et", " Et puis", " Et puis\n\nUn autre"])
    rerender(<Markdown live>{start + more}</Markdown>);
  expect(parses.count).toBe(4);
});
