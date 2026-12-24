// @vitest-environment jsdom
import { useState } from "react";
import { afterEach, expect, test } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { Config } from "../../lib/types";
import { testConfig } from "../../lib/testConfig";
import { Hooks } from "./Hooks";

afterEach(cleanup);

test("a hook is added, filled in and removed without mixing up the others", () => {
  let config: Config = testConfig;
  function Settings() {
    const [draft, setDraft] = useState(testConfig);
    config = draft;
    return <Hooks draft={draft} update={setDraft} />;
  }
  render(<Settings />);
  const add = screen.getByRole("button", { name: "Ajouter un hook" });
  fireEvent.click(add);
  fireEvent.click(add);
  const type = (label: string, index: number, value: string) =>
    fireEvent.change(screen.getAllByLabelText(new RegExp(label))[index], { target: { value } });
  type("Commande", 0, "prettier {file}");
  type("Fichiers", 0, "*.ts, ");
  type("Commande", 1, "npm test");
  type("Fichiers", 1, "*.rs, *.toml");
  fireEvent.click(screen.getAllByRole("radio", { name: "À la fin du travail" })[1]);
  expect(config.agent.hooks).toEqual([
    { command: "prettier {file}", files: ["*.ts"], when: "edit" },
    { command: "npm test", files: ["*.rs", "*.toml"], when: "end" },
  ]);

  fireEvent.click(screen.getAllByRole("button", { name: "Supprimer" })[0]);
  expect(config.agent.hooks).toHaveLength(1);
  fireEvent.click(screen.getByRole("radio", { name: "Avant une action" }));
  expect(config.agent.hooks[0].when).toBe("before");
  // The filters shown are those of the hook that is left.
  expect((screen.getByLabelText(/Fichiers/) as HTMLInputElement).value).toBe("*.rs, *.toml");
});
