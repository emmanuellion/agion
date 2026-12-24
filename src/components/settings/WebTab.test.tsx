// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { testConfig } from "../../lib/testConfig";
import { WebTab } from "./WebTab";

afterEach(cleanup);

test("the keys of the relay services can be filled in, whatever the chosen one", () => {
  const draft = structuredClone(testConfig);
  draft.tools = {
    ...draft.tools,
    web_provider: "duckduckgo",
    brave_api_key: "",
    tavily_api_key: "",
    searxng_url: "",
  };
  const { unmount } = render(<WebTab draft={draft} update={vi.fn()} expert={false} />);
  expect(screen.queryByLabelText("API key Tavily")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Ajouter un moteur de secours" }));
  expect(screen.getByLabelText("API key Tavily")).toBeTruthy();
  expect(screen.getByLabelText("API key Brave Search")).toBeTruthy();
  unmount();

  // One that is filled in stays visible: it is in use.
  draft.tools = { ...draft.tools, tavily_api_key: "x" };
  render(<WebTab draft={draft} update={vi.fn()} expert={false} />);
  expect(screen.getByLabelText("API key Tavily")).toBeTruthy();
});
