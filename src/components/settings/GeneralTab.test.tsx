// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { disable, enable, isEnabled } from "@tauri-apps/plugin-autostart";
import type { Config } from "../../lib/types";
import { Starters } from "../chat/EmptyState";
import { GeneralTab } from "./GeneralTab";

vi.mock("@tauri-apps/plugin-opener", () => ({ revealItemInDir: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
vi.mock("@tauri-apps/plugin-autostart", () => ({
  isEnabled: vi.fn(),
  enable: vi.fn(),
  disable: vi.fn(),
}));

const config = {
  agent: { workspace: "/w" },
  ui: {
    theme: "system",
    expert_mode: false,
    chat_width: "medium",
    starters: [{ label: "Résumer", text: "Résume le dernier document." }],
    keep_running: false,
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

test("suggestions are edited, added up to six and removed", () => {
  render(<Host />);
  fireEvent.change(screen.getByLabelText("Bouton de la suggestion 1"), {
    target: { value: "Résumé" },
  });
  expect(latest.ui.starters[0]).toEqual({ label: "Résumé", text: "Résume le dernier document." });

  const add = screen.getByRole("button", { name: "Ajouter une suggestion" }) as HTMLButtonElement;
  for (let count = 1; count < 6; count += 1) fireEvent.click(add);
  expect(latest.ui.starters).toHaveLength(6);
  expect(add.disabled).toBe(true);
  fireEvent.change(screen.getByLabelText("Demande de la suggestion 2"), {
    target: { value: "Cherche les nouveautés." },
  });
  expect(latest.ui.starters[1].text).toBe("Cherche les nouveautés.");

  fireEvent.click(screen.getByRole("button", { name: "Supprimer la suggestion 1" }));
  expect(latest.ui.starters).toHaveLength(5);
  expect(latest.ui.starters[0].text).toBe("Cherche les nouveautés.");
});

test("the welcome screen offers the suggestions of the settings, or none", () => {
  const onPick = vi.fn();
  const { rerender, container } = render(
    <Starters starters={config.ui.starters} onPick={onPick} />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Résumer" }));
  expect(onPick).toHaveBeenCalledWith("Résume le dernier document.");
  rerender(<Starters starters={[]} onPick={onPick} />);
  expect(container.innerHTML).toBe("");
});
