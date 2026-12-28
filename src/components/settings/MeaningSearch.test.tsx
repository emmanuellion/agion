// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { api } from "../../lib/api";
import type { MeaningStatus } from "../../lib/types";
import { MeaningSearch } from "./MeaningSearch";

vi.mock("../../lib/api", () => ({
  api: { meaningStatus: vi.fn(), meaningInstall: vi.fn(), meaningRemove: vi.fn() },
  errorMessage: (cause: unknown) => String(cause),
}));

const status = (over: Partial<MeaningStatus>): MeaningStatus => ({
  state: "absent",
  done: 0,
  total: 0,
  error: null,
  size: 121_000_000,
  ...over,
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

test("downloads the model, follows it, then removes it", async () => {
  const look = vi.mocked(api.meaningStatus);
  look.mockResolvedValue(status({}));
  vi.mocked(api.meaningInstall).mockResolvedValue(undefined);
  vi.mocked(api.meaningRemove).mockResolvedValue(undefined);
  render(<MeaningSearch />);
  const install = await screen.findByText("Télécharger le model");

  look.mockResolvedValue(status({ state: "downloading", done: 5, total: 121_000_000 }));
  fireEvent.click(install);
  expect(await screen.findByRole("progressbar")).toBeTruthy();
  expect(screen.getByText("Annuler le téléchargement")).toBeTruthy();

  look.mockResolvedValue(status({ state: "ready" }));
  const remove = await screen.findByText("Supprimer le model", {}, { timeout: 2000 });
  look.mockResolvedValue(status({}));
  fireEvent.click(remove);
  expect(await screen.findByText("Télécharger le model")).toBeTruthy();
  expect(api.meaningRemove).toHaveBeenCalledOnce();
});

test("says why a download stopped, and offers it again", async () => {
  vi.mocked(api.meaningStatus).mockResolvedValue(status({ error: "Téléchargement interrompu" }));
  render(<MeaningSearch />);
  expect((await screen.findByRole("alert")).textContent).toContain("interrompu");
  expect(screen.getByText("Télécharger le model")).toBeTruthy();
});
