// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { Markdown } from "./Markdown";
import { api } from "../../lib/api";
import type { FilePreview } from "../../lib/types";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));

vi.mock("../../lib/api", () => ({
  api: { previewFile: vi.fn() },
  errorMessage: (cause: unknown) => String(cause),
}));

// jsdom measures nothing: Mermaid cannot draw in it.
const drawn = vi.hoisted(() => vi.fn());
vi.mock("mermaid", () => ({ default: { initialize: vi.fn(), render: drawn } }));

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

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

test("pictures and sounds of this computer show in the answer, once read", async () => {
  vi.mocked(api.previewFile).mockImplementation(async (path) => {
    const kind = path.endsWith(".mp3") ? "audio" : "image";
    return { name: "x", path, kind, content: `data:${kind}/x;base64,AA` } as FilePreview;
  });
  const open = vi.fn();
  const text = "![Mon chat](<C:/Mes images/chat é.webp>) ![Chanson](C:\\sons\\a.mp3)";
  const { container, rerender } = render(<Markdown onOpenPath={open}>{text}</Markdown>);

  fireEvent.click(await screen.findByAltText("Mon chat"));
  // In large over the window (Lightbox), not in the side panel.
  expect(open).not.toHaveBeenCalled();
  expect(container.querySelector("audio")?.getAttribute("src")).toBe("data:audio/x;base64,AA");
  // The rest of the answer arrives: nothing is read again.
  rerender(<Markdown onOpenPath={open}>{`${text} suite`}</Markdown>);
  expect(vi.mocked(api.previewFile).mock.calls.map(([path]) => path)).toEqual([
    "C:/Mes images/chat é.webp",
    "C:\\sons\\a.mp3",
  ]);
});

test("a remote or network picture is never loaded by itself", () => {
  render(
    <Markdown>
      {
        "![a](https://x.test/a.png) ![b](//serveur/b.png) ![c](<\\\\\\\\serveur\\c.png>) ![d](file:////serveur/d.png)"
      }
    </Markdown>,
  );
  expect(api.previewFile).not.toHaveBeenCalled();
});

test("formulas are set, and a price stays a price", async () => {
  const { container } = render(
    <Markdown>{"Soit $a/b.txt$ pour $5 et $6.\n\n$$\n\\frac{1}{2}\n$$"}</Markdown>,
  );
  await waitFor(() => expect(container.querySelectorAll(".formula").length).toBe(2));
  expect(container.querySelectorAll(".formula--block .mfrac").length).toBeGreaterThan(0);
  expect(container.querySelector(".local-path")).toBeNull();
  expect(container.textContent).toContain("pour $5 et $6.");
});

test("a formula that does not read stays as written", async () => {
  const { container } = render(<Markdown>{"$$\n\\frac{1\n$$"}</Markdown>);
  await waitFor(() => expect(container.querySelector("pre")).toBeNull());
  expect(container.textContent).toContain("\\frac{1");
});

test("a diagram is drawn once complete, and says when it cannot be", async () => {
  const text = "```mermaid\ngraph TD; A-->B\n```";
  const { container, rerender } = render(<Markdown live>{text}</Markdown>);
  expect(container.querySelector("pre")?.textContent).toContain("A-->B");
  drawn.mockResolvedValueOnce({ svg: "<svg><text>A</text></svg>" });
  rerender(<Markdown>{text}</Markdown>);
  await waitFor(() => expect(container.querySelector(".diagram__drawing svg")).toBeTruthy());

  drawn.mockRejectedValueOnce(new Error("Parse error"));
  rerender(<Markdown>{"```mermaid\ngraph ???\n```"}</Markdown>);
  await waitFor(() => expect(container.textContent).toContain("contient une erreur"));
  expect(container.querySelector("pre")?.textContent).toContain("graph ???");
});

test("one click copies a whole block, not the inline code", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
  render(<Markdown>{"Avec `npm test` :\n\n```\n  ligne 1\n\nligne 2\n```"}</Markdown>);
  fireEvent.click(screen.getByRole("button", { name: "Tout copier" }));
  expect((await screen.findByRole("button", { name: "Copié" })).textContent).toBe("Copié");
  expect(writeText).toHaveBeenCalledWith("  ligne 1\n\nligne 2");
  vi.unstubAllGlobals();
});

test("a refused copy is said, not hidden", async () => {
  const writeText = vi.fn().mockRejectedValue(new DOMException("denied", "NotAllowedError"));
  vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
  render(<Markdown>{"```\ntexte\n```"}</Markdown>);
  fireEvent.click(screen.getByRole("button", { name: "Tout copier" }));
  await screen.findByRole("button", { name: "Copie impossible" });
  expect(screen.queryByRole("button", { name: "Copié" })).toBeNull();
  vi.unstubAllGlobals();
});

test("one click copies a whole quote as it was written, without its marks", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
  const quote = "> Intro\n>\n> ## Règles\n> 1. **Lis** `a.md`\n>    - puis\n>\n> > cité";
  render(<Markdown>{`Prompt réécrit\n\n${quote}\n\nSuite`}</Markdown>);
  // One button: the quote inside has none of its own.
  fireEvent.click(screen.getByRole("button", { name: "Tout copier" }));
  await screen.findByRole("button", { name: "Copié" });
  expect(writeText).toHaveBeenCalledWith(
    "Intro\n\n## Règles\n1. **Lis** `a.md`\n   - puis\n\n> cité",
  );
  vi.unstubAllGlobals();
});
