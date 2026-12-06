// @vitest-environment jsdom
import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { Markdown } from "./Markdown";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));

afterEach(cleanup);

function links(text: string) {
  const { container } = render(<Markdown>{text}</Markdown>);
  return [...container.querySelectorAll("a.local-path")].map((link) => link.textContent);
}

test("a bare name with an extension in the text is not a file link", () => {
  expect(links("Le projet utilise Node.js et Vue.js, réglés dans config.json.")).toEqual([]);
});

test("a name with a folder separator in the text is a file link", () => {
  expect(links("Voir src/app.ts et docs\\guide.md.")).toEqual(["src/app.ts", "docs\\guide.md"]);
});

test("absolute paths in the text stay file links", () => {
  expect(links("Écrit dans /home/moi/rapport.md.")).toEqual(["/home/moi/rapport.md"]);
});

test("a bare name in inline code stays a file link", () => {
  expect(links("Ouvre `config.json` puis `src/lib`.")).toEqual(["config.json", "src/lib"]);
});
