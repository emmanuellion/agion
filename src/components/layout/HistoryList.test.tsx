// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { BackupInfo } from "../../lib/types";
import { api } from "../../lib/api";
import { HistoryList } from "./HistoryList";

vi.mock("../../lib/api", () => ({ api: { listBackups: vi.fn() }, errorMessage: String }));

const entry = (patch: Partial<BackupInfo>): BackupInfo => ({
  id: "1",
  label: "modifier notes.txt",
  created_at: new Date(2026, 11, 7, 9, 5).getTime(),
  restored: false,
  session: "a",
  command: false,
  undoable: true,
  paths: ["/w/notes.txt"],
  later: [],
  ...patch,
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

test("each operation shows what it touched, and only the ones that can go back offer it", async () => {
  vi.mocked(api.listBackups).mockResolvedValue([
    entry({
      id: "3",
      label: "déplacer deux fichiers",
      paths: ["/w/a.txt", "/w/b.txt", "/w/c.txt"],
    }),
    entry({ id: "2", label: "écrire gros.bin", undoable: false }),
    entry({ id: "1", restored: true }),
  ]);
  const onUndo = vi.fn();
  render(<HistoryList revision={0} onUndo={onUndo} />);

  await waitFor(() => expect(screen.getByText("déplacer deux fichiers")).toBeTruthy());
  expect(screen.getByText(/a\.txt et 2 autres$/)).toBeTruthy();
  expect(screen.getByText("Non sauvegardée")).toBeTruthy();
  expect(screen.getByText("Annulée")).toBeTruthy();
  // One way back only: the two others have nothing to undo.
  expect(screen.getAllByRole("button")).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "Annuler « déplacer deux fichiers »" }));
  expect(onUndo).toHaveBeenCalledWith(expect.objectContaining({ id: "3" }));
});

test("the list is read again when the agent touched files, and says when it is empty", async () => {
  vi.mocked(api.listBackups).mockResolvedValue([]);
  const { rerender } = render(<HistoryList revision={0} onUndo={() => {}} />);
  await waitFor(() => expect(screen.getByText(/Aucune modification enregistrée/)).toBeTruthy());

  vi.mocked(api.listBackups).mockResolvedValue([entry({})]);
  rerender(<HistoryList revision={1} onUndo={() => {}} />);
  await waitFor(() => expect(screen.getByText("modifier notes.txt")).toBeTruthy());
  expect(api.listBackups).toHaveBeenCalledTimes(2);
});
