// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { ApiProfile, ModelUsage, UsageSummary } from "../../lib/types";
import { api } from "../../lib/api";
import { choose } from "../../lib/testSelect";
import { UsageSection } from "./UsageSection";

vi.mock("../../lib/api", () => ({
  api: {
    getApiUsage: vi.fn(),
    fetchApiCredit: vi.fn(),
    setCreditReference: vi.fn(),
    clearCreditReference: vi.fn(),
    setModelPrice: vi.fn(),
    setCreditAlert: vi.fn(),
  },
  errorMessage: String,
}));

const profile = {
  id: "p1",
  name: "DeepSeek",
  base_url: "https://api.deepseek.com",
  api_key: "sk-1",
  model: "flash",
} as ApiProfile;
const none = { requests: 0, input: 0, cached: 0, output: 0 };
const flash = (patch: Partial<ModelUsage> = {}): ModelUsage => ({
  model: "flash",
  today: { requests: 2, input: 1_000, cached: 4_000, output: 300 },
  month: none,
  total: none,
  since_reference: null,
  price: null,
  ...patch,
});
const usage = (summary: UsageSummary) => vi.mocked(api.getApiUsage).mockResolvedValue(summary);
/** Non-breaking spaces of French numbers, as plain spaces. */
const text = (element: HTMLElement) => (element.textContent ?? "").replace(/\s/g, " ");

beforeEach(() => {
  vi.mocked(api.fetchApiCredit).mockResolvedValue(null);
  usage({ models: [], reference: null });
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

test("shows the balance the service reports, and no form to type one", async () => {
  vi.mocked(api.fetchApiCredit).mockResolvedValue({
    remaining: 12.34,
    currency: "EUR",
    spent: null,
    source: "DeepSeek",
  });
  usage({ models: [flash()], reference: null });
  render(<UsageSection profile={profile} expert={false} />);

  await waitFor(() => expect(text(screen.getByText(/12,34/))).toBe("12,34 €"));
  expect(screen.getByText(/^Lu chez DeepSeek/)).toBeTruthy();
  expect(api.fetchApiCredit).toHaveBeenCalledWith("https://api.deepseek.com", "sk-1");
  expect(screen.queryByLabelText("Montant restant")).toBeNull();
  // The row of today: 2 requests, 5 000 tokens in of which 4 000 from the cache, 300 out.
  const today = screen.getByRole("row", { name: /Aujourd'hui/ });
  expect(text(today)).toBe("Aujourd'hui25 k4 k300");
  // No price anywhere: no column of dashes.
  expect(screen.queryByRole("columnheader", { name: "Coût" })).toBeNull();
  // The service gives the balance: prices are for advanced settings only.
  expect(screen.queryByText(/^Prix de flash/)).toBeNull();
});

test("without a balance from the service, a typed amount becomes the statement", async () => {
  const saved: UsageSummary = {
    models: [flash({ since_reference: none })],
    reference: { amount: 1012.5, currency: "EUR", at: Date.UTC(2026, 11, 7, 9), spent: null },
  };
  vi.mocked(api.setCreditReference).mockResolvedValue(saved);
  render(<UsageSection profile={profile} expert={false} />);

  await waitFor(() => expect(screen.getByText("Inconnu")).toBeTruthy());
  const save = screen.getByRole("button", { name: "Enregistrer le relevé" }) as HTMLButtonElement;
  expect(save.disabled).toBe(true);
  fireEvent.change(screen.getByLabelText("Montant restant"), { target: { value: "1 012,5" } });
  choose(screen.getByLabelText("Devise"), "EUR");
  fireEvent.click(save);

  await waitFor(() => expect(text(screen.getByText(/^Environ/))).toBe("Environ 1 012,50 €"));
  expect(api.setCreditReference).toHaveBeenCalledWith("p1", 1012.5, "EUR", null);
  expect(screen.getByRole("row", { name: /Depuis le relevé/ })).toBeTruthy();
  expect((screen.getByLabelText("Montant restant") as HTMLInputElement).value).toBe("");
});

test("the statement loses the cost of what was consumed since, at the saved prices", async () => {
  usage({
    models: [
      flash({
        since_reference: { requests: 4, input: 1_000_000, cached: 2_000_000, output: 500_000 },
        price: { input: 2, cached: 0.5, output: 8 },
      }),
      flash({ model: "pro", since_reference: { requests: 1, input: 10, cached: 0, output: 5 } }),
    ],
    reference: { amount: 10, currency: "EUR", at: Date.UTC(2026, 11, 7, 9), spent: null },
  });
  render(<UsageSection profile={profile} expert={false} />);

  // 10 € minus 2 + 1 + 4 € of flash; pro has no price and is said so.
  await waitFor(() => expect(text(screen.getByText(/^Environ/))).toBe("Environ 3,00 €"));
  expect(screen.getByText(/Prix manquant pour pro/)).toBeTruthy();
  expect(screen.getByText(/^Prix de flash, par million de tokens \(EUR\)/)).toBeTruthy();
  expect((screen.getByLabelText("Entrée") as HTMLInputElement).value).toBe("2");
  expect(screen.getByRole("columnheader", { name: "Coût" })).toBeTruthy();
});

test("a key that only tells its spending makes the statement exact", async () => {
  vi.mocked(api.fetchApiCredit).mockResolvedValue({
    remaining: null,
    currency: "USD",
    spent: 4.5,
    source: "OpenRouter",
  });
  usage({
    models: [flash()],
    reference: { amount: 10, currency: "USD", at: Date.UTC(2026, 11, 7, 9), spent: 3 },
  });
  vi.mocked(api.setCreditReference).mockResolvedValue({ models: [], reference: null });
  render(<UsageSection profile={profile} expert={false} />);

  // 10 $ minus the 1,50 $ OpenRouter says the key spent since: no "Environ", no prices.
  await waitFor(() => expect(screen.getByText(/dépensés depuis selon OpenRouter/)).toBeTruthy());
  expect(text(screen.getByText(/^8,50/))).toBe("8,50 $US");
  expect(screen.queryByText(/^Prix de flash/)).toBeNull();
  // A new statement keeps what the service says was spent at that moment.
  fireEvent.change(screen.getByLabelText("Montant restant"), { target: { value: "20" } });
  fireEvent.click(screen.getByRole("button", { name: "Enregistrer le relevé" }));
  await waitFor(() => expect(api.setCreditReference).toHaveBeenCalledWith("p1", 20, "USD", 4.5));
});

test("prices are saved for the model of the connection, and three empty fields forget them", async () => {
  vi.mocked(api.setModelPrice).mockResolvedValue({ models: [], reference: null });
  render(<UsageSection profile={profile} expert={false} />);
  await waitFor(() => expect(screen.getByText("Inconnu")).toBeTruthy());

  const save = screen.getByRole("button", { name: "Enregistrer les prix" }) as HTMLButtonElement;
  fireEvent.change(screen.getByLabelText("Entrée"), { target: { value: "0,28" } });
  expect(save.disabled).toBe(true);
  fireEvent.change(screen.getByLabelText("Sortie"), { target: { value: "0.42" } });
  fireEvent.click(save);
  await waitFor(() =>
    expect(api.setModelPrice).toHaveBeenCalledWith(
      "p1",
      "flash",
      { input: 0.28, cached: null, output: 0.42 },
      "USD",
    ),
  );
  // The form stays as typed and says it is saved.
  await waitFor(() => expect(screen.getByText("Prix enregistrés.")).toBeTruthy());
  expect((screen.getByLabelText("Sortie") as HTMLInputElement).value).toBe("0.42");

  fireEvent.change(screen.getByLabelText("Entrée"), { target: { value: "" } });
  fireEvent.change(screen.getByLabelText("Sortie"), { target: { value: "" } });
  fireEvent.click(screen.getByRole("button", { name: "Enregistrer les prix" }));
  await waitFor(() =>
    expect(api.setModelPrice).toHaveBeenLastCalledWith("p1", "flash", null, "USD"),
  );
});

test("a refused key is said, with a way to ask again", async () => {
  vi.mocked(api.fetchApiCredit).mockRejectedValue("clé refusée par le service");
  render(<UsageSection profile={profile} expert={false} />);
  await waitFor(() => expect(screen.getByText(/clé refusée par le service/)).toBeTruthy());
  vi.mocked(api.fetchApiCredit).mockResolvedValue({
    remaining: 1,
    currency: "USD",
    spent: null,
    source: "DeepSeek",
  });
  fireEvent.click(screen.getByRole("button", { name: "Actualiser" }));
  await waitFor(() => expect(screen.getByText(/^Lu chez DeepSeek/)).toBeTruthy());
  expect(screen.queryByText(/clé refusée/)).toBeNull();
});

test("the alert threshold is saved, and an empty field goes back to the default", async () => {
  vi.mocked(api.fetchApiCredit).mockResolvedValue({
    remaining: 3,
    currency: "EUR",
    spent: null,
    source: "DeepSeek",
  });
  usage({ models: [], reference: null, alert_below: 5 });
  vi.mocked(api.setCreditAlert).mockResolvedValue({ models: [], reference: null, alert_below: 2 });
  render(<UsageSection profile={profile} expert={false} />);

  const field = (await screen.findByLabelText(
    "Me prévenir quand il reste moins de",
  )) as HTMLInputElement;
  await waitFor(() => expect(field.value).toBe("5"));
  // 3 € left under a threshold of 5: the amount is shown as low.
  expect(screen.getByText(/^3,00/).className).toContain("is-out");

  fireEvent.change(field, { target: { value: "2,5" } });
  fireEvent.click(screen.getByRole("button", { name: "Enregistrer le seuil" }));
  await waitFor(() => expect(api.setCreditAlert).toHaveBeenCalledWith("p1", 2.5));
  await waitFor(() => expect(screen.getByText("Seuil enregistré.")).toBeTruthy());

  fireEvent.change(field, { target: { value: "" } });
  fireEvent.click(screen.getByRole("button", { name: "Enregistrer le seuil" }));
  await waitFor(() => expect(api.setCreditAlert).toHaveBeenLastCalledWith("p1", null));
});
