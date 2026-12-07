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
  render(<ApprovalCard request={request("apply_patch", { patch })} onDecision={() => {}} />);

  const diff = screen.getByLabelText("Patch proposé");
  const added = [...diff.querySelectorAll(".diff__added")].map((line) => line.textContent);
  const removed = [...diff.querySelectorAll(".diff__removed")].map((line) => line.textContent);
  expect(added).toEqual(["+après"]);
  expect(removed).toEqual(["-avant"]);
  // File headers and context stay neutral.
  expect(diff.textContent).toContain("+++ b/x.txt");
  expect(diff.textContent).toContain("garde");
});

test("write_file says it replaces an existing file", () => {
  render(
    <ApprovalCard
      request={request("write_file", { path: "a.txt", content: "x" })}
      onDecision={() => {}}
    />,
  );
  expect(screen.getByText(/Remplace tout le contenu du fichier s'il existe déjà/)).toBeTruthy();
});

test("write_file in append mode or without overwrite says so", () => {
  const { rerender } = render(
    <ApprovalCard
      request={request("write_file", { path: "a.txt", content: "x", append: true })}
      onDecision={() => {}}
    />,
  );
  expect(screen.getByText(/Ajoute ce texte à la fin du fichier/)).toBeTruthy();

  rerender(
    <ApprovalCard
      request={request("write_file", { path: "a.txt", content: "x", overwrite: false })}
      onDecision={() => {}}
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
    />,
  );
  const refuse = screen.getByRole("button", { name: "Refuser" });
  expect(document.activeElement).toBe(refuse);
  fireEvent.keyDown(refuse, { key: "Escape" });
  expect(onDecision).toHaveBeenCalledWith(false);
});
