// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { api } from "../../lib/api";
import type { PassageStatus } from "../../lib/types";
import { PassageBanner } from "./PassageBanner";

let emit: (status: PassageStatus) => void = () => {};
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (_: string, callback: (event: { payload: unknown }) => void) => {
    emit = (payload) => callback({ payload });
    return () => {};
  }),
}));
vi.mock("../../lib/api", () => ({
  api: { getPassage: vi.fn(), closePassage: vi.fn() },
  errorMessage: String,
}));

const key = { found: true, encrypted: true, in_agent: false, in_keychain: false };
const opened = (minutes: number): PassageStatus => ({
  open: { session_id: "a", until: Date.now() + minutes * 60_000 },
  key,
});
const show = async (onError = vi.fn()) => {
  render(<PassageBanner sessions={[{ id: "a", title: "Le banc" }]} onError={onError} />);
  await act(async () => {});
  return onError;
};

beforeEach(() => {
  vi.useFakeTimers();
  vi.mocked(api.getPassage).mockResolvedValue({ open: null, key });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

test("closed: nothing on screen and no timer", async () => {
  await show();
  expect(screen.queryByRole("region")).toBeNull();
  expect(vi.getTimerCount()).toBe(0);
});

test("open: it names the conversation, counts down, and goes at the end", async () => {
  await show();
  act(() => emit(opened(2)));
  expect(screen.getByText(/Le banc/)).toBeTruthy();
  expect(screen.getByText("2 min restantes")).toBeTruthy();
  act(() => void vi.advanceTimersByTime(60_000));
  expect(screen.getByText("1 min restantes")).toBeTruthy();
  act(() => void vi.advanceTimersByTime(60_000));
  expect(screen.queryByRole("region")).toBeNull();
  expect(vi.getTimerCount()).toBe(0);
});

test("one click closes it, and a failure is said while it stays", async () => {
  vi.mocked(api.getPassage).mockResolvedValue(opened(5));
  vi.mocked(api.closePassage).mockRejectedValueOnce("raté");
  const onError = await show();
  const click = () =>
    act(async () => void fireEvent.click(screen.getByRole("button", { name: "Fermer le pont" })));
  await click();
  expect(onError).toHaveBeenCalledWith("raté");
  expect(screen.getByRole("region")).toBeTruthy();
  vi.mocked(api.closePassage).mockResolvedValueOnce({ open: null, key });
  await click();
  expect(screen.queryByRole("region")).toBeNull();
});
