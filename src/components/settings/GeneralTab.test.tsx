// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { disable, enable, isEnabled } from "@tauri-apps/plugin-autostart";
import type { Config } from "../../lib/types";
import { GeneralTab } from "./GeneralTab";

vi.mock("@tauri-apps/plugin-opener", () => ({ revealItemInDir: vi.fn() }));
vi.mock("@tauri-apps/plugin-autostart", () => ({
  isEnabled: vi.fn(),
  enable: vi.fn(),
  disable: vi.fn(),
}));

const config = {
  agent: { workspace: "/w" },
  phone: { enabled: false, token: "" },
  ui: {
    theme: "system",
    expert_mode: false,
    chat_width: "medium",
    starters: [{ label: "Résumer", text: "Résume le dernier document." }],
    keep_running: false,
    palette: "sable",
    accent: "",
    sounds: false,
    discord: false,
    discord_status: true,
    discord_project: false,
    discord_app: "",
  },
} as unknown as Config;

let latest = config;
function Host() {
  const [draft, setDraft] = useState(config);
  latest = draft;
  return <GeneralTab draft={draft} update={setDraft} expert={false} appInfo={null} />;
}

// With braces: a value returned here would be called as a teardown.
beforeEach(() => {
  vi.mocked(isEnabled).mockResolvedValue(false);
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

test("opening Agion with the session is kept by the system and applies at once", async () => {
  render(<Host />);
  const login = screen.getByRole("switch", {
    name: /Lancer Agion à l'ouverture de session/,
  }) as HTMLInputElement;
  await waitFor(() => expect(isEnabled).toHaveBeenCalledTimes(1));
  expect(login.checked).toBe(false);

  // The switch shows what the system answers after the change, not what was clicked.
  vi.mocked(isEnabled).mockResolvedValue(true);
  fireEvent.click(login);
  await waitFor(() => expect(login.checked).toBe(true));
  expect(enable).toHaveBeenCalledTimes(1);

  vi.mocked(isEnabled).mockResolvedValue(false);
  fireEvent.click(login);
  await waitFor(() => expect(login.checked).toBe(false));
  expect(disable).toHaveBeenCalledTimes(1);
  // Nothing of it is in the draft of the settings.
  expect(latest).toBe(config);
});

test("a refusal of the system is said, and the switch stays where it was", async () => {
  vi.mocked(enable).mockRejectedValue("écriture du lancement refusée");
  render(<Host />);
  const login = screen.getByRole("switch", {
    name: /Lancer Agion à l'ouverture de session/,
  }) as HTMLInputElement;
  fireEvent.click(login);
  expect(await screen.findByText("écriture du lancement refusée")).toBeTruthy();
  expect(login.checked).toBe(false);
});

test("keeping Agion alive without its window is a setting like the others", () => {
  render(<Host />);
  fireEvent.click(screen.getByRole("switch", { name: /Garder Agion actif/ }));
  expect(latest.ui.keep_running).toBe(true);
});

test("Discord shows nothing by default, and the project only when asked", () => {
  render(<Host />);
  expect(screen.queryByLabelText(/^ID de l'application Discord/)).toBeNull();
  fireEvent.click(screen.getByRole("switch", { name: /Afficher Agion sur mon profil/ }));
  fireEvent.change(screen.getByLabelText(/^ID de l'application Discord/), {
    target: { value: " 123a45 " },
  });
  expect(latest.ui).toMatchObject({ discord: true, discord_app: "12345", discord_project: false });
  fireEvent.click(screen.getByRole("switch", { name: /Montrer le nom du projet/ }));
  expect(latest.ui.discord_project).toBe(true);
  fireEvent.click(screen.getByRole("switch", { name: /Montrer si l'agent travaille/ }));
  expect(screen.queryByRole("switch", { name: /Montrer le nom du projet/ })).toBeNull();
});
