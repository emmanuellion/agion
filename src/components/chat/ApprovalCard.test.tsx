// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { ApprovalRequest } from "../../lib/types";
import { ApprovalCard } from "./ApprovalCard";

afterEach(cleanup);

function request(name: string, args: unknown): ApprovalRequest {
  return {
    session_id: "s",
    call_id: "c",
    name,
    args,
    risk: "write",
    summary: "Résumé",
    reason: "",
  };
}

test("an apply_patch patch shows its added and removed lines in colour", () => {
  const patch = "--- a/x.txt\n+++ b/x.txt\n@@ -1,2 +1,2 @@\n garde\n-avant\n+après";
  render(
    <ApprovalCard
      request={request("apply_patch", { patch })}
      onDecision={() => {}}
      onAlways={() => {}}
    />,
  );

  const diff = screen.getByLabelText("Patch proposé");
  const added = [...diff.querySelectorAll(".diff__added")].map((line) => line.textContent);
  const removed = [...diff.querySelectorAll(".diff__removed")].map((line) => line.textContent);
  expect(added).toEqual(["+après"]);
  expect(removed).toEqual(["-avant"]);
  // File headers and context stay neutral.
  expect(diff.textContent).toContain("+++ b/x.txt");
  expect(diff.textContent).toContain("garde");
});

test("a question is answered by a click, by a few words, or skipped", () => {
  const onDecision = vi.fn();
  const question = {
    ...request("ask_user", { content: "Quel format ?" }),
    choices: [
      { value: "Word", label: "Word" },
      { value: "PDF", label: "PDF" },
    ],
  };
  render(<ApprovalCard request={question} onDecision={onDecision} onAlways={() => {}} />);
  expect(screen.getByRole("heading", { name: "Quel format ?" })).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "PDF" }));
  expect(onDecision).toHaveBeenLastCalledWith("PDF");

  // What is being typed elsewhere must not become the answer.
  expect(document.activeElement).toBe(screen.getByRole("dialog"));
  const field = screen.getByLabelText("Ta réponse");
  // Enter on an empty field answers nothing.
  fireEvent.submit(field);
  expect(onDecision).toHaveBeenCalledTimes(1);
  fireEvent.change(field, { target: { value: "  Du Markdown " } });
  fireEvent.submit(field);
  expect(onDecision).toHaveBeenLastCalledWith("Du Markdown");

  fireEvent.keyDown(field, { key: "Escape" });
  expect(onDecision).toHaveBeenLastCalledWith(false);
});

test("write_file says it replaces an existing file", () => {
  render(
    <ApprovalCard
      request={request("write_file", { path: "a.txt", content: "x" })}
      onDecision={() => {}}
      onAlways={() => {}}
    />,
  );
  expect(screen.getByText(/Remplace tout le contenu du fichier s'il existe déjà/)).toBeTruthy();
});

test("write_file in append mode or without overwrite says so", () => {
  const { rerender } = render(
    <ApprovalCard
      request={request("write_file", { path: "a.txt", content: "x", append: true })}
      onDecision={() => {}}
      onAlways={() => {}}
    />,
  );
  expect(screen.getByText(/Ajoute ce texte à la fin du fichier/)).toBeTruthy();

  rerender(
    <ApprovalCard
      request={request("write_file", { path: "a.txt", content: "x", overwrite: false })}
      onDecision={() => {}}
      onAlways={() => {}}
    />,
  );
  expect(screen.getByText(/Crée un nouveau fichier/)).toBeTruthy();
});

test("the card takes the focus on Refuser, and Escape inside it refuses", () => {
  const onDecision = vi.fn();
  render(
    <ApprovalCard
      request={request("write_file", { path: "a.txt", content: "x" })}
      onDecision={onDecision}
      onAlways={() => {}}
    />,
  );
  const refuse = screen.getByRole("button", { name: "Refuser" });
  expect(document.activeElement).toBe(refuse);
  fireEvent.keyDown(refuse, { key: "Escape" });
  expect(onDecision).toHaveBeenCalledWith(false);
});

test("the reason is shown, in red only for what does not come back", () => {
  const card = (risk: string, reason: string) => (
    <ApprovalCard
      request={{ ...request("run_command", { command: "x" }), risk, reason } as ApprovalRequest}
      onDecision={() => {}}
      onAlways={() => {}}
    />
  );
  const { rerender } = render(card("shell", "Elle peut modifier des fichiers."));
  expect(screen.getByText("Elle peut modifier des fichiers.").className).toBe("approval__note");
  expect(screen.getByRole("button", { name: "Autoriser" }).className).toContain("primary");

  rerender(card("destructive", "« rm » supprime."));
  expect(screen.getByText("« rm » supprime.").className).toBe("approval__warning");
  expect(screen.getByRole("button", { name: "Autoriser" }).className).toContain("danger");
});

test("Toujours autoriser says what it covers, and is absent when it is not offered", () => {
  const onAlways = vi.fn();
  const onDecision = vi.fn();
  const always = {
    tool: "run_command",
    target: "npm test",
    folder: "/ws",
    label: "la commande « npm test »",
  };
  const { rerender } = render(
    <ApprovalCard
      request={{ ...request("run_command", { command: "npm test" }), risk: "shell", always }}
      onDecision={onDecision}
      onAlways={onAlways}
    />,
  );
  expect(
    screen.getByText(/ne demandera plus pour la commande « npm test », dans \/ws/),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Toujours autoriser" }));
  expect(onAlways).toHaveBeenCalledWith(always);
  expect(onDecision).not.toHaveBeenCalled();

  rerender(
    <ApprovalCard
      request={request("delete_path", { path: "a" })}
      onDecision={onDecision}
      onAlways={onAlways}
    />,
  );
  expect(screen.queryByRole("button", { name: "Toujours autoriser" })).toBeNull();
});

test("⌘Entrée allows, but not in the instant the request appears", () => {
  vi.useFakeTimers();
  const onDecision = vi.fn();
  render(
    <ApprovalCard
      request={{ ...request("write_file", { path: "a", content: "b" }), asked_at: Date.now() }}
      onDecision={onDecision}
      onAlways={() => {}}
    />,
  );
  fireEvent.keyDown(window, { key: "Enter", metaKey: true });
  expect(onDecision).not.toHaveBeenCalled();
  vi.advanceTimersByTime(500);
  fireEvent.keyDown(window, { key: "Enter", metaKey: true });
  expect(onDecision).toHaveBeenCalledTimes(1);
  expect(onDecision.mock.lastCall![0]).toBe(true);
  vi.useRealTimers();
});

test("a request waits without limit, and gives an hour only for a scheduled task", () => {
  const card = (patience_ms?: number) => (
    <ApprovalCard
      request={{ ...request("write_file", { path: "a.txt", content: "a" }), patience_ms }}
      onDecision={() => {}}
      onAlways={() => {}}
    />
  );
  const { rerender } = render(card());
  expect(screen.getByText("Échap refuse. L'agent attend ta réponse.")).toBeTruthy();
  rerender(card(3_600_000));
  expect(screen.getByText(/Échap refuse\. Sans réponse à .+, la tâche s'arrête\./)).toBeTruthy();
});
