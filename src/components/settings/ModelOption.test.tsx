// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, test } from "vitest";
import { testConfig } from "../../lib/testConfig";
import type { Config } from "../../lib/types";
import { ReviewTab } from "./ReviewTab";

afterEach(cleanup);

test("an option with its own model is off until one is picked, and off again without it", () => {
  const profile = {
    id: "p1",
    name: "DeepSeek",
    base_url: "https://api.deepseek.com",
    model: "deepseek-flash",
  } as Config["model"]["profiles"][number];
  const config: Config = {
    ...testConfig,
    model: { ...testConfig.model, profiles: [profile] },
  };
  let latest = config;
  function Host() {
    const [draft, setDraft] = useState(config);
    latest = draft;
    return <ReviewTab draft={draft} update={setDraft} expert={false} apiModels={{}} />;
  }
  render(<Host />);
  const option = screen.getByRole<HTMLInputElement>("switch", { name: /Faire relire/ });
  expect(option.checked).toBe(false);
  expect(screen.queryByRole("combobox")).toBeNull();

  fireEvent.click(option);
  expect(latest.agent.reviewer).toBeNull();
  expect(screen.getByText(/sans lui, l'option reste désactivée/)).toBeTruthy();

  fireEvent.change(screen.getByRole("combobox"), { target: { value: "p1 deepseek-flash" } });
  expect(latest.agent.reviewer).toMatchObject({ profile: "p1", model: "deepseek-flash" });

  fireEvent.click(option);
  expect(latest.agent.reviewer).toBeNull();
  expect(screen.queryByRole("combobox")).toBeNull();

  // The proof is asked for from the start.
  const proof = screen.getByRole<HTMLInputElement>("switch", { name: /Demander la preuve/ });
  expect(proof.checked).toBe(true);
  fireEvent.click(proof);
  expect(latest.agent.prove_answers).toBe(false);
});
