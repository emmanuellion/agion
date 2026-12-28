// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { ApiProfile, UsageSummary } from "../../lib/types";
import { api } from "../../lib/api";
import { programUrl } from "../../lib/models";
import { BLANK } from "../../lib/services";
import { until, UsageCard } from "./UsageCard";

vi.mock("../../lib/api", () => ({
  api: { getSessionCost: vi.fn(async () => null), getApiUsage: vi.fn(), fetchApiCredit: vi.fn() },
}));

const nothing: UsageSummary = { models: [], reference: null };
const show = (profile?: Partial<ApiProfile>) =>
  render(
    <UsageCard
      sessionId="a"
      usage={{ prompt_tokens: 100, completion_tokens: 20, total_tokens: 120, cached_tokens: 75 }}
      turns={2}
      context={{ tokens: 50, budget: 200 }}
      profile={profile && { ...BLANK, id: "p", name: "Service", ...profile }}
      revision=""
      onClose={() => {}}
    />,
  );

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(api.getApiUsage).mockResolvedValue(nothing);
  vi.mocked(api.fetchApiCredit).mockResolvedValue(null);
});
afterEach(cleanup);

test("a Claude account shows how full each window is and when it starts again", async () => {
  const at = Date.now();
  const window = { left: null, limit: null, at };
  vi.mocked(api.getApiUsage).mockResolvedValue({
    ...nothing,
    windows: {
      seven_day: { ...window, used: 0.45, resets_at: at / 1000 - 60 },
      five_hour: { ...window, used: 0.67, resets_at: at / 1000 + 7800 },
    },
  });
  show({ base_url: programUrl("claude-code") });
  expect(await screen.findByText("67 % utilisé")).toBeTruthy();
  expect(screen.getByText(/dans 2 h 1\d/)).toBeTruthy();
  // Over already: its share would be wrong.
  expect(screen.queryByText("45 % utilisé")).toBeNull();
  expect(screen.getByText(/^Remis à zéro/)).toBeTruthy();
  expect(screen.getByText("100, dont 75 % en cache")).toBeTruthy();
  expect(api.fetchApiCredit).not.toHaveBeenCalled();
});

test("an API shows its credit, or says that it tells nothing", async () => {
  vi.mocked(api.fetchApiCredit).mockResolvedValue({
    remaining: 8.43,
    currency: "USD",
    spent: null,
    source: "DeepSeek",
  });
  show({ base_url: "https://api.deepseek.com" });
  expect(await screen.findByText(/8,43/)).toBeTruthy();
  cleanup();
  vi.mocked(api.fetchApiCredit).mockRejectedValue(new Error("hors ligne"));
  show({ base_url: "https://x.fr/v1" });
  expect(await screen.findByText(/n'a communiqué ni quota/)).toBeTruthy();
});

test("a model of this computer has no quota and asks nobody", () => {
  show();
  expect(screen.getByText(/ni quota, ni crédit/)).toBeTruthy();
  expect(api.getApiUsage).not.toHaveBeenCalled();
});

test("a wait reads in minutes, hours, then days", () => {
  const minute = 60_000;
  expect([1, 60, 130, 1440, 4560].map((count) => until(count * minute))).toEqual([
    "1 min",
    "1 h",
    "2 h 10",
    "1 j",
    "3 j 4 h",
  ]);
});
