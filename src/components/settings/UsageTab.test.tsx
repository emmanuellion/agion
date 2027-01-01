// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { testConfig } from "../../lib/testConfig";
import type { UsageReport } from "../../lib/types";
import { UsageTab } from "./UsageTab";

const answer = vi.hoisted(() => ({ report: null as unknown }));
vi.mock("../../lib/api", () => ({
  api: { getUsageReport: async () => answer.report },
  errorMessage: String,
}));
afterEach(cleanup);

const line = { model: "opus", requests: 1, input: 1000, cached: 9000, output: 500 };
const REPORT: UsageReport = {
  today: "2027-01-01",
  lines: [
    { ...line, day: "2026-12-01", profile: "gone", project: null },
    { ...line, day: "2026-12-31", profile: "perso", project: "agion" },
    { ...line, day: "2027-01-01", profile: "perso", project: "", cached: 1000 },
  ],
  prices: [],
  warm: [{ day: "2026-12-31", pings: 3, read: 27_000, resumed: 1, saved: 9000 }],
};

function open(report: UsageReport) {
  answer.report = report;
  const onOpenSettings = vi.fn();
  const profiles = [{ id: "perso", name: "Claude Perso" }];
  const draft = { ...testConfig, model: { ...testConfig.model, profiles } };
  render(<UsageTab draft={draft as never} onOpenSettings={onOpenSettings} />);
  return onOpenSettings;
}
const names = () => screen.getAllByRole("rowheader").map((cell) => cell.textContent);

test("the period picks the days, the projects and the connections", async () => {
  const onOpenSettings = open(REPORT);
  await screen.findByText("Par projet");
  expect(names()).toEqual(expect.arrayContaining(["agion", "Discussions libres"]));
  expect(names()).toContain("opusClaude Perso");
  expect(names()).not.toContain("Projet inconnu");
  fireEvent.click(screen.getByRole("radio", { name: "90 jours" }));
  expect(names()).toContain("Projet inconnu");
  expect(names()).toContain("opusConnexion supprimée");
  fireEvent.click(screen.getByRole("button", { name: "Renseigner les prix" }));
  expect(onOpenSettings).toHaveBeenCalledWith("providers");
});

test("the arrows read the chart day by day", async () => {
  open(REPORT);
  const chart = await screen.findByRole("group", { name: /^Tokens par jour/ });
  fireEvent.keyDown(chart, { key: "End" });
  expect(screen.getByRole("status").textContent).toContain("1 janv.");
  fireEvent.keyDown(chart, { key: "ArrowLeft" });
  expect(screen.getByRole("status").textContent).toContain("31 déc.");
});

test("the flame says whether it is worth it, and an empty ledger says so", async () => {
  open(REPORT);
  expect(await screen.findByText(/^Elle vaut le coup/)).toBeTruthy();
  cleanup();
  open({ ...REPORT, warm: [{ ...REPORT.warm[0], resumed: 0, saved: 0 }] });
  expect(await screen.findByText(/^Pour l'instant/)).toBeTruthy();
  cleanup();
  open({ ...REPORT, lines: [], warm: [] });
  expect(await screen.findByText(/^Rien n'a été consommé/)).toBeTruthy();
  expect(screen.getByText(/^Elle n'a pas servi/)).toBeTruthy();
});
