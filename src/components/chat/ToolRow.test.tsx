// @vitest-environment jsdom
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { Message } from "../../lib/types";
import { ToolGroup, ToolRow } from "./ToolRow";

vi.mock("../../lib/api", () => ({
  api: { readPreview: vi.fn(async () => null) },
}));

afterEach(cleanup);

function tool(content: string, meta: Message["meta"], name = "outil"): Message {
  return { id: "m", role: "tool", content, name, created_at: 0, meta };
}

function head(container: HTMLElement) {
  return container.querySelector(".tool__head") as HTMLButtonElement;
}

test("a successful call shows its summary, count and duration, then its detail", () => {
  const message = tool(JSON.stringify({ result: { entries: [1, 2, 3] } }), {
    tool: "list_dir",
    risk: "read",
    summary: "Lister src",
    args: '{"path":"src"}',
    duration_ms: 1200,
  });
  const { container } = render(<ToolRow message={message} onOpenPath={() => {}} />);

  expect(head(container).textContent).toBe("Lister src3 éléments1.2 s");
  expect(head(container).getAttribute("aria-expanded")).toBe("false");
  expect(container.querySelector(".tool__icon")?.getAttribute("class")).toContain("risk-read");
  expect(container.querySelector(".tool")?.className).toBe("tool");
  expect(container.querySelector(".tool__body")).toBeNull();

  fireEvent.click(head(container));
  const body = container.querySelector(".tool__body");
  expect(head(container).getAttribute("aria-expanded")).toBe("true");
  expect(body?.querySelectorAll(".tool__label")[0].textContent).toBe("Arguments de list_dir");
  expect(body?.querySelectorAll("pre")[0].textContent).toBe('{\n  "path": "src"\n}');
  expect(body?.querySelectorAll(".tool__label")[1].textContent).toBe("Résultat");
  expect(body?.querySelectorAll("pre")[1].textContent).toContain('"entries"');
});

test("a failed call shows Échec and its error until opened, never a count", () => {
  const message = tool(JSON.stringify({ error: "introuvable", result: { entries: [1] } }), {
    tool: "read_file",
    risk: "write",
    summary: "Lire a.txt",
    is_error: true,
  });
  const { container } = render(<ToolRow message={message} onOpenPath={() => {}} />);

  expect(container.querySelector(".tool")?.className).toBe("tool is-failed");
  expect(head(container).textContent).toBe("Lire a.txtÉchec");
  expect(container.querySelector(".tool__error")?.textContent).toBe("introuvable");

  fireEvent.click(head(container));
  expect(container.querySelector(".tool__error")).toBeNull();
});

test("checks of an artifact are listed with a link to the file", () => {
  const onOpenPath = vi.fn();
  const result = {
    path: "/ws/a.html",
    checks: [
      { label: "Titre", ok: true },
      { label: "Liens", ok: false, detail: "2 cassés" },
    ],
  };
  const message = tool(JSON.stringify({ result }), {
    tool: "inspect_artifact",
    risk: "read",
    summary: "Vérifier a.html",
  });
  const { container, getByText } = render(<ToolRow message={message} onOpenPath={onOpenPath} />);

  expect(head(container).textContent).toBe("Vérifier a.html1 sur 2 contrôles");
  const checks = [...container.querySelectorAll(".artifact__checks li")];
  expect(checks.map((item) => [item.className, item.textContent])).toEqual([
    ["is-ok", "Titre"],
    ["is-failed", "Liens2 cassés"],
  ]);
  fireEvent.click(getByText("Ouvrir le fichier"));
  expect(onOpenPath).toHaveBeenCalledWith("/ws/a.html");
});

test("a call without meta falls back on its name and plain text", () => {
  const { container } = render(
    <ToolRow message={tool("texte brut", null, "mon_outil")} onOpenPath={() => {}} />,
  );
  expect(head(container).textContent).toBe("mon_outil");
  expect(container.querySelector(".tool__icon")?.getAttribute("class")).toContain("risk-read");
  expect(container.querySelector(".artifact")).toBeNull();

  fireEvent.click(head(container));
  expect(container.querySelector(".tool__label")?.textContent).toBe("Arguments de mon_outil");
  expect(container.querySelectorAll(".tool__body pre")[1].textContent).toBe('"texte brut"');
});

test("an exit code other than zero is the count", () => {
  const message = tool(JSON.stringify({ result: { exit_code: 2 } }), {
    tool: "run_command",
    risk: "shell",
    summary: "npm test",
  });
  const { container } = render(<ToolRow message={message} onOpenPath={() => {}} />);
  expect(head(container).textContent).toBe("npm testcode 2");
  expect(container.querySelector(".tool__icon")?.getAttribute("class")).toContain("risk-shell");
});

function calls(count: number, failedAt = -1): Message[] {
  return Array.from({ length: count }, (_, index) => ({
    id: `m${index}`,
    role: "tool" as const,
    content: index === failedAt ? "introuvable" : "{}",
    created_at: 0,
    meta: {
      tool: "read_file",
      summary: `Lire ${index}`,
      duration_ms: 100,
      is_error: index === failedAt,
    },
  }));
}

test("a finished group of three calls or more folds to its summary and keeps the failed call", () => {
  const { container } = render(
    <ToolGroup messages={calls(4, 2)} live={false} onOpenPath={() => {}} />,
  );
  const head = container.querySelector(".tools__head") as HTMLButtonElement;
  expect(head.textContent).toBe("4 actions1 échec400 ms");
  expect(head.getAttribute("aria-expanded")).toBe("false");
  expect(
    [...container.querySelectorAll(".tool .tool__summary")].map((el) => el.textContent),
  ).toEqual(["Lire 2"]);

  fireEvent.click(head);
  expect(container.querySelectorAll(".tool")).toHaveLength(4);
});

test("a group stays open while the agent works, and a short group never folds", () => {
  const live = render(<ToolGroup messages={calls(4)} live onOpenPath={() => {}} />);
  expect(live.container.querySelectorAll(".tool")).toHaveLength(4);
  live.unmount();

  const short = render(<ToolGroup messages={calls(2)} live={false} onOpenPath={() => {}} />);
  expect(short.container.querySelector(".tools__head")).toBeNull();
  expect(short.container.querySelectorAll(".tool")).toHaveLength(2);
});
