// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import type { Session } from "../lib/types";
import { useAgentRun } from "./useAgentRun";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("../lib/api", () => ({
  api: { sendMessage: vi.fn(async () => Promise.reject("message trop long")) },
  errorMessage: String,
}));

test("a refused send reports false and shows a toast, not the run error box", async () => {
  const toast = vi.fn();
  const { result } = renderHook(() => useAgentRun(toast, () => {}));
  act(() => result.current.setSession({ id: "s1", messages: [] } as unknown as Session));
  let sent = true;
  await act(async () => {
    sent = await result.current.send("bonjour");
  });
  expect(sent).toBe(false);
  expect(toast).toHaveBeenCalledWith("error", "message trop long");
  expect(result.current.error).toBeNull();
  expect(result.current.running).toBe(false);
});
