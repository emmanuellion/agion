// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { testConfig } from "../../lib/testConfig";
import type { Config } from "../../lib/types";
import { Starters } from "../chat/EmptyState";
import { AppearanceTab } from "./AppearanceTab";

const config: Config = {
  ...testConfig,
  ui: {
    ...testConfig.ui,
    starters: [{ label: "Résumer", text: "Résume le dernier document." }],
  },
};

let latest = config;
function Host() {
  const [draft, setDraft] = useState(config);
  latest = draft;
  return <AppearanceTab draft={draft} update={setDraft} expert={false} />;
}

afterEach(cleanup);

test("the look is picked in the settings, down to any colour", () => {
  render(<Host />);
  fireEvent.click(screen.getByRole("radio", { name: "Lagon" }));
  expect(latest.ui.palette).toBe("lagon");
  fireEvent.click(screen.getByRole("radio", { name: "Encre" }));
  fireEvent.click(screen.getByRole("radio", { name: "Bleu" }));
  expect(latest.ui).toMatchObject({ palette: "encre", accent: "#3b82c4" });
  fireEvent.change(screen.getByLabelText("Autre couleur"), { target: { value: "#123456" } });
  expect(latest.ui.accent).toBe("#123456");
  fireEvent.click(screen.getByRole("radio", { name: "Celle de l'ambiance" }));
  expect(latest.ui.accent).toBe("");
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

test("the token counter and the cache timer are on, and can be switched off", () => {
  render(<Host />);
  fireEvent.click(screen.getByRole("switch", { name: /Compteur de tokens/ }));
  expect(latest.ui.token_counter).toBe(false);
  fireEvent.click(screen.getByRole("switch", { name: /Minuteur du cache/ }));
  expect(latest.ui.cache_meter).toBe(false);
});
