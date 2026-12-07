// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { McpPrompt, McpResource } from "../../lib/types";
import { api } from "../../lib/api";
import { PromptPicker } from "./PromptPicker";

vi.mock("../../lib/api", () => ({
  api: {
    mcpListPrompts: vi.fn(),
    mcpGetPrompt: vi.fn(),
    mcpListResources: vi.fn(),
    mcpReadResource: vi.fn(),
  },
  errorMessage: String,
}));

const SUMMARY: McpPrompt = {
  server: "docs",
  name: "resume",
  title: "Résumer",
  description: "Résume un texte",
  arguments: [
    { name: "texte", description: "Le texte à résumer", required: true },
    { name: "ton", description: "", required: false },
  ],
};
const HELLO: McpPrompt = {
  server: "docs",
  name: "bonjour",
  title: "bonjour",
  description: "",
  arguments: [],
};

const GUIDE: McpResource = {
  server: "docs",
  uri: "doc://guide",
  title: "Guide",
  description: "Le guide de rédaction",
};

// With braces: a value returned here would be called as a teardown.
beforeEach(() => {
  // Servers without resources, unless a test gives some.
  vi.mocked(api.mcpListResources).mockResolvedValue({ resources: [], errors: [] });
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

function open(onInsert = vi.fn(), onError = vi.fn(), onAttach = vi.fn()) {
  render(<PromptPicker onInsert={onInsert} onAttach={onAttach} onError={onError} />);
  fireEvent.click(screen.getByRole("button", { name: "MCP" }));
  return { onInsert, onError, onAttach };
}

test("the prompts are asked when the menu opens, and one without arguments goes straight in", async () => {
  vi.mocked(api.mcpListPrompts).mockResolvedValue({ prompts: [SUMMARY, HELLO], errors: [] });
  vi.mocked(api.mcpGetPrompt).mockResolvedValue("Bonjour !");
  expect(api.mcpListPrompts).not.toHaveBeenCalled();
  const { onInsert } = open();
  expect(screen.getByText("Lecture des serveurs…")).toBeTruthy();

  // Actions, not a choice among several: nothing is checked.
  const items = await screen.findAllByRole("menuitem");
  expect(items.map((item) => item.textContent)).toEqual([
    "Résumerdocs · promptRésume un texte",
    "bonjourdocs · prompt",
  ]);
  fireEvent.click(items[1]);
  await waitFor(() => expect(onInsert).toHaveBeenCalledWith("Bonjour !"));
  expect(api.mcpGetPrompt).toHaveBeenCalledWith("docs", "bonjour", {});
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("a prompt with arguments asks for them, and waits for the required ones", async () => {
  vi.mocked(api.mcpListPrompts).mockResolvedValue({ prompts: [SUMMARY], errors: [] });
  vi.mocked(api.mcpGetPrompt).mockResolvedValue("Résume : abc");
  const { onInsert } = open();
  fireEvent.click(await screen.findByRole("menuitem", { name: /Résumer/ }));

  const dialog = screen.getByRole("dialog", { name: "Prompt « Résumer »" });
  expect(dialog.textContent).toContain("Le texte à résumer");
  const add = screen.getByRole("button", { name: "Ajouter au message" }) as HTMLButtonElement;
  expect(add.disabled).toBe(true);
  expect(screen.getByLabelText(/ton \(facultatif\)/)).toBeTruthy();
  fireEvent.change(screen.getByLabelText(/^texte/), { target: { value: "abc" } });
  expect(add.disabled).toBe(false);
  fireEvent.click(add);

  // The argument left empty is not sent.
  await waitFor(() => expect(onInsert).toHaveBeenCalledWith("Résume : abc"));
  expect(api.mcpGetPrompt).toHaveBeenCalledWith("docs", "resume", { texte: "abc" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

test("a server that fails is named, and a prompt that fails keeps its form open", async () => {
  vi.mocked(api.mcpListPrompts).mockResolvedValue({
    prompts: [SUMMARY],
    errors: ["serveur MCP « agenda » indisponible : pas de réponse après 20 s"],
  });
  vi.mocked(api.mcpGetPrompt).mockRejectedValue("le serveur a refusé prompts/get : non");
  const { onInsert, onError } = open();
  expect((await screen.findByRole("status")).textContent).toContain("agenda");

  fireEvent.click(screen.getByRole("menuitem", { name: /Résumer/ }));
  fireEvent.change(screen.getByLabelText(/^texte/), { target: { value: "abc" } });
  fireEvent.click(screen.getByRole("button", { name: "Ajouter au message" }));
  await waitFor(() =>
    expect(onError).toHaveBeenCalledWith("le serveur a refusé prompts/get : non"),
  );
  expect(onInsert).not.toHaveBeenCalled();
  expect(screen.getByRole("dialog")).toBeTruthy();
});

test("servers without any prompt or resource say so", async () => {
  vi.mocked(api.mcpListPrompts).mockResolvedValue({ prompts: [], errors: [] });
  open();
  expect(
    await screen.findByText("Tes serveurs MCP ne proposent ni prompt ni ressource."),
  ).toBeTruthy();
  expect(screen.queryByRole("menuitem")).toBeNull();
});

test("the resources come after the prompts, and one picked is joined as a file", async () => {
  vi.mocked(api.mcpListPrompts).mockResolvedValue({ prompts: [HELLO], errors: [] });
  vi.mocked(api.mcpListResources).mockResolvedValue({ resources: [GUIDE], errors: [] });
  vi.mocked(api.mcpReadResource).mockResolvedValue({ name: "Guide.md", data: "IyBHdWlkZQ==" });
  const { onInsert, onAttach } = open();
  const items = await screen.findAllByRole("menuitem");
  expect(items.map((item) => item.textContent)).toEqual([
    "bonjourdocs · prompt",
    "Guidedocs · ressourceLe guide de rédaction",
  ]);

  fireEvent.click(items[1]);
  await waitFor(() => expect(onAttach).toHaveBeenCalledWith("Guide.md", "IyBHdWlkZQ=="));
  expect(api.mcpReadResource).toHaveBeenCalledWith("docs", "doc://guide", "Guide");
  // Joined, not written in the message.
  expect(onInsert).not.toHaveBeenCalled();
  expect(api.mcpGetPrompt).not.toHaveBeenCalled();
});

test("a resource that cannot be read is said, and a server that fails is named once", async () => {
  const down = "serveur MCP « agenda » indisponible : pas de réponse après 20 s";
  vi.mocked(api.mcpListPrompts).mockResolvedValue({ prompts: [], errors: [down] });
  vi.mocked(api.mcpListResources).mockResolvedValue({ resources: [GUIDE], errors: [down] });
  vi.mocked(api.mcpReadResource).mockRejectedValue("ressource inconnue");
  const { onError, onAttach } = open();
  // The same failure answers both questions: it is shown once.
  expect((await screen.findByRole("status")).textContent).toBe(down);

  fireEvent.click(screen.getByRole("menuitem", { name: /Guide/ }));
  await waitFor(() => expect(onError).toHaveBeenCalledWith("ressource inconnue"));
  expect(onAttach).not.toHaveBeenCalled();
});
