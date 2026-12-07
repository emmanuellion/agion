// @vitest-environment jsdom
import { renderHook, waitFor } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";
import type { ApiProfile, UsageSummary } from "../lib/types";
import { api } from "../lib/api";
import { useCredit } from "./useCredit";

vi.mock("../lib/api", () => ({
  api: { getApiUsage: vi.fn(), fetchApiCredit: vi.fn() },
  errorMessage: String,
}));

const profile = {
  id: "p1",
  name: "DeepSeek",
  base_url: "https://api.deepseek.com",
  api_key: "sk-1",
} as ApiProfile;
const empty: UsageSummary = { models: [], reference: null, alert_below: null };
const balance = (remaining: number) =>
  vi
    .mocked(api.fetchApiCredit)
    .mockResolvedValue({ remaining, currency: "EUR", spent: null, source: "DeepSeek" });
const plain = (text: string | undefined) => (text ?? "").replace(/\s/g, " ");

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(api.getApiUsage).mockResolvedValue(empty);
});

test("shows what the service says is left, without a warning above the threshold", async () => {
  balance(8.43);
  const toast = vi.fn();
  const { result } = renderHook(() => useCredit(profile, 0, toast));
  await waitFor(() => expect(plain(result.current?.text)).toBe("8,43 €"));
  expect(result.current?.low).toBe(false);
  expect(toast).not.toHaveBeenCalled();
});

test("a low credit is said once, then again only after it went back up", async () => {
  balance(0.4);
  const toast = vi.fn();
  const { result, rerender } = renderHook(({ tick }) => useCredit(profile, tick, toast), {
    initialProps: { tick: 0 },
  });
  await waitFor(() => expect(result.current?.low).toBe(true));
  expect(toast).toHaveBeenCalledTimes(1);
  expect(plain(toast.mock.calls[0][1])).toBe("Crédit bas chez DeepSeek : il reste 0,40 €.");

  // Another run ends: still low, no second message.
  rerender({ tick: 1 });
  await waitFor(() => expect(api.fetchApiCredit).toHaveBeenCalledTimes(2));
  expect(toast).toHaveBeenCalledTimes(1);

  balance(20);
  rerender({ tick: 2 });
  await waitFor(() => expect(result.current?.low).toBe(false));
  balance(0.1);
  rerender({ tick: 3 });
  await waitFor(() => expect(toast).toHaveBeenCalledTimes(2));
});

test("the threshold is the one the user set", async () => {
  balance(4);
  vi.mocked(api.getApiUsage).mockResolvedValue({ ...empty, alert_below: 5 });
  const { result } = renderHook(() => useCredit(profile, 0, vi.fn()));
  await waitFor(() => expect(result.current?.low).toBe(true));
});

test("an estimate from a statement is marked as one, and survives a service that fails", async () => {
  vi.mocked(api.fetchApiCredit).mockRejectedValue("service injoignable");
  vi.mocked(api.getApiUsage).mockResolvedValue({
    models: [],
    reference: { amount: 10, currency: "EUR", at: 1, spent: null },
    alert_below: null,
  });
  const { result } = renderHook(() => useCredit(profile, 0, vi.fn()));
  await waitFor(() => expect(plain(result.current?.text)).toBe("≈ 10,00 €"));
});

test("nothing is shown without a connection, or when the credit is unknown", async () => {
  vi.mocked(api.fetchApiCredit).mockResolvedValue(null);
  const { result, rerender } = renderHook(
    ({ on }) => useCredit(on ? profile : undefined, 0, vi.fn()),
    {
      initialProps: { on: true },
    },
  );
  await waitFor(() => expect(api.getApiUsage).toHaveBeenCalled());
  expect(result.current).toBeNull();
  rerender({ on: false });
  expect(result.current).toBeNull();
});
