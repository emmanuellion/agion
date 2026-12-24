// @vitest-environment jsdom
import { renderHook } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";
import type { BackupInfo, Message, Session } from "../lib/types";
import { api } from "../lib/api";
import { useUndo } from "./useUndo";

vi.mock("../lib/api", () => ({
  api: {
    undoLast: vi.fn(async () => "Annulé."),
    undoBackup: vi.fn(async () => "Annulé."),
    listBackups: vi.fn(async () => []),
    rewindSession: vi.fn(async () => ({ id: "a" })),
  },
  errorMessage: String,
}));

function setup() {
  const spies = { toast: vi.fn(), confirm: vi.fn(), changed: vi.fn() };
  const { result } = renderHook(() => useUndo(spies.toast, spies.confirm, spies.changed));
  return { ...result.current, ...spies };
}
const entry = (id: string, later: string[] = []) => ({ id, label: id, later }) as BackupInfo;
const message = { id: "m", created_at: 10 } as Message;

beforeEach(() => vi.clearAllMocks());

test("the last change is undone, and a failure is said", async () => {
  const { undo, toast, changed } = setup();
  await undo();
  expect(toast).toHaveBeenLastCalledWith("success", "Annulé.");
  expect(changed).toHaveBeenCalledOnce();
  vi.mocked(api.undoLast).mockRejectedValueOnce("rien à annuler");
  await undo();
  expect(toast).toHaveBeenLastCalledWith("error", "rien à annuler");
});

test("undoing under later changes asks first", () => {
  const { undoBackup, confirm } = setup();
  undoBackup(entry("seule"));
  expect(api.undoBackup).toHaveBeenCalledWith("seule");
  undoBackup(entry("vieille", ["récente"]));
  expect(api.undoBackup).toHaveBeenCalledTimes(1);
  confirm.mock.calls[0][0].onConfirm();
  expect(api.undoBackup).toHaveBeenLastCalledWith("vieille");
});

test("a rewind waits for the confirmation, then gives the message back", async () => {
  const { rewind, confirm } = setup();
  const after = vi.fn(async (_: Session) => {});
  await rewind("a", message, after);
  expect(api.rewindSession).not.toHaveBeenCalled();
  confirm.mock.calls[0][0].onConfirm();
  await vi.waitFor(() => expect(after).toHaveBeenCalledWith({ id: "a" }));
  expect(api.rewindSession).toHaveBeenCalledWith("a", "m");
});

test("a request is undone in order, and stops at the first failure", async () => {
  const { undoWork, confirm, toast } = setup();
  undoWork({ entries: [entry("2"), entry("1")], partial: false, overwrites: false } as never);
  vi.mocked(api.undoBackup).mockRejectedValueOnce("fichier ouvert");
  confirm.mock.calls[0][0].onConfirm();
  await vi.waitFor(() => expect(toast).toHaveBeenCalledWith("error", "fichier ouvert"));
  expect(vi.mocked(api.undoBackup).mock.calls).toEqual([["2"]]);
});
