// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, test, vi } from "vitest";
import type { Config } from "../../lib/types";
import { Starters } from "../chat/EmptyState";
import { GeneralTab } from "./GeneralTab";

vi.mock("@tauri-apps/plugin-opener", () => ({ revealItemInDir: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));

const config = {
  agent: { workspace: "/w" },
  ui: {
    theme: "system",
    expert_mode: false,
    chat_width: "medium",
    starters: [{ label: "Résumer", text: "Résume le dernier document." }],
  },
} as unknown as Config;

let latest = config;
function Host() {
  const [draft, setDraft] = useState(config);
  latest = draft;
  return <GeneralTab draft={draft} update={setDraft} expert={false} appInfo={null} />;
}

afterEach(cleanup);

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
