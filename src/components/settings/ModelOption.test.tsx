// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, test } from "vitest";
import { testConfig } from "../../lib/testConfig";
import type { Config } from "../../lib/types";
import { choicesOf, choose } from "../../lib/testSelect";
import { AgentTab } from "./AgentTab";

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
    return <AgentTab draft={draft} update={setDraft} expert={false} apiModels={{}} />;
  }
  render(<Host />);
  /** The list after the one of the effort. */
  const picker = () => screen.getAllByRole("combobox")[1] as HTMLElement | undefined;
  const option = screen.getByRole<HTMLInputElement>("switch", { name: /Faire relire/ });
  expect(option.checked).toBe(false);
  expect(picker()).toBeUndefined();

  fireEvent.click(option);
  expect(latest.agent.reviewer).toBeNull();
  expect(screen.getByText(/sans lui, l'option reste désactivée/)).toBeTruthy();

  choose(picker()!, choicesOf(picker()!)[1]);
  expect(latest.agent.reviewer).toMatchObject({ profile: "p1", model: "deepseek-flash" });

  fireEvent.click(option);
  expect(latest.agent.reviewer).toBeNull();
  expect(picker()).toBeUndefined();

  // The proof is asked for until turned off.
  const proof = screen.getByRole<HTMLInputElement>("switch", { name: /Contrôler la réponse/ });
  expect(proof.checked).toBe(true);
  fireEvent.click(proof);
  expect(latest.agent.check_claims).toBe(false);
});
