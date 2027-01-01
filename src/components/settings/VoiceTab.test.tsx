// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { api } from "../../lib/api";
import { testConfig } from "../../lib/testConfig";
import type { VoiceStatus } from "../../lib/types";
import { choose } from "../../lib/testSelect";
import { VoiceTab } from "./VoiceTab";

vi.mock("../../lib/api", () => ({
  api: { voiceStatus: vi.fn(), voiceInstall: vi.fn(), voiceRemove: vi.fn() },
  errorMessage: String,
}));

const status = vi.mocked(api.voiceStatus);

afterEach(cleanup);

const READY: VoiceStatus = {
  state: "ready",
  model: "large-v3",
  device: "cuda",
  compute_type: "float16",
  error: null,
  source: "Swarm",
  size: null,
  done: 0,
};
/** The same tab on a Mac, where Agion downloads the model. */
const ON_MAC: VoiceStatus = { ...READY, device: "metal", source: "Agion", size: 574_041_195 };

test("the engine says it is ready, and where it comes from", async () => {
  status.mockResolvedValue(READY);
  render(<VoiceTab draft={testConfig} update={() => {}} expert={false} />);
  await waitFor(() => expect(screen.getByText("large-v3 · GPU (CUDA) · prêt")).toBeTruthy());
  expect(screen.getByText(/Installation trouvée : celle de Swarm/)).toBeTruthy();
});

test("an engine at rest says when it loads, and can be removed", async () => {
  status.mockResolvedValue({ ...ON_MAC, state: "idle", device: null });
  render(<VoiceTab draft={testConfig} update={() => {}} expert={false} />);
  await screen.findByText("large-v3 · installé, se charge quand tu dictes");
  expect(screen.getByRole("button", { name: "Supprimer le model" })).toBeTruthy();
});

test("a missing engine says what to install", async () => {
  status.mockResolvedValue({ ...READY, state: "missing", device: null, source: null });
  render(<VoiceTab draft={testConfig} update={() => {}} expert={false} />);
  await waitFor(() => expect(screen.getByText(/Moteur introuvable/)).toBeTruthy());
  expect(screen.getByText(/installe Whisper large-v3/)).toBeTruthy();
});

test("the switch turns dictation off, and the language is kept", async () => {
  status.mockResolvedValue(READY);
  let draft = testConfig;
  const update = vi.fn((change: (config: typeof testConfig) => typeof testConfig) => {
    draft = change(draft);
  });
  const { rerender } = render(<VoiceTab draft={draft} update={update} expert={false} />);
  const language = () => screen.getByRole<HTMLButtonElement>("combobox", { name: /Langue/ });
  choose(language(), "English");
  expect(draft.ui.voice_language).toBe("en");

  fireEvent.click(screen.getByRole("switch", { name: /Dicter à la voix/ }));
  expect(draft.ui.voice).toBe(false);
  rerender(<VoiceTab draft={draft} update={update} expert={false} />);
  // Off, the language has nothing to say.
  expect(language().disabled).toBe(true);
});

test("on a Mac, the missing model is downloaded from here, and the download can be given up", async () => {
  status.mockResolvedValue({ ...ON_MAC, state: "missing", device: null, source: null });
  vi.mocked(api.voiceInstall).mockImplementation(async () => {
    status.mockResolvedValue({ ...ON_MAC, state: "downloading", done: 100 * 1024 * 1024 });
  });
  vi.mocked(api.voiceRemove).mockImplementation(async () => {
    status.mockResolvedValue({ ...ON_MAC, state: "missing" });
  });
  render(<VoiceTab draft={testConfig} update={() => {}} expert={false} />);
  await screen.findByText(/Il faut télécharger un model de 547 Mo/);

  fireEvent.click(screen.getByRole("button", { name: "Télécharger le model" }));
  await screen.findByText(/Téléchargement : 100 Mo sur 547 Mo/);
  expect(screen.getByRole("progressbar")).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Annuler le téléchargement" }));
  await screen.findByRole("button", { name: "Télécharger le model" });
});

test("a failed download says why and can be tried again", async () => {
  status.mockResolvedValue({ ...ON_MAC, state: "missing", error: "Téléchargement interrompu" });
  render(<VoiceTab draft={testConfig} update={() => {}} expert={false} />);
  expect((await screen.findByRole("alert")).textContent).toBe("Téléchargement interrompu");
  expect(screen.getByRole("button", { name: "Télécharger le model" })).toBeTruthy();
});

test("once ready, the model can be removed", async () => {
  status.mockResolvedValue(ON_MAC);
  render(<VoiceTab draft={testConfig} update={() => {}} expert={false} />);
  await screen.findByText(/puce graphique du Mac · prêt/);
  expect(screen.getByRole("button", { name: "Supprimer le model" })).toBeTruthy();
  expect(screen.queryByText(/Installation trouvée/)).toBeNull();
});
