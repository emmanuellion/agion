// @vitest-environment jsdom
import { useState } from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { Config } from "../../lib/types";
import { McpServers, splitCommand } from "./McpServers";

vi.mock("../../lib/api", () => ({
  api: { mcpListTools: vi.fn(async () => [{ server: "fs", tool: "read", name: "mcp__fs__read", description: "", read_only: true }]) },
  errorMessage: String,
}));

afterEach(cleanup);

test("a command line keeps quoted paths together", () => {
  expect(splitCommand('npx -y server "C:\Mes documents" --flag')).toEqual([
    "npx",
    "-y",
    "server",
    "C:\Mes documents",
    "--flag",
  ]);
});

test("a server is added, filled from one command line and tested", async () => {
  // McpServers reads and writes only draft.tools.
  const CONFIG = { tools: { disabled: [], mcp_servers: [] } } as unknown as Config;
  let latest: Config = CONFIG;
  function Host() {
    const [draft, setDraft] = useState<Config>(CONFIG);
    latest = draft;
    return <McpServers draft={draft} update={(change) => setDraft(change)} expert={false} />;
  }
  render(<Host />);
  fireEvent.click(screen.getByRole("button", { name: "Ajouter un serveur MCP" }));
  fireEvent.change(screen.getByLabelText(/^Nom/), { target: { value: "fs" } });
  fireEvent.change(screen.getByLabelText(/^Commande/), {
    target: { value: 'npx -y @modelcontextprotocol/server-filesystem "C:\Mes documents"' },
  });
  fireEvent.change(screen.getByLabelText(/^Variables/), {
    target: { value: "TOKEN=abc\nignorée" },
  });
  expect(latest.tools.mcp_servers).toEqual([
    {
      name: "fs",
      command: "npx",
      args: ["-y", "@modelcontextprotocol/server-filesystem", "C:\Mes documents"],
      env: { TOKEN: "abc" },
      enabled: true,
    },
  ]);
  fireEvent.click(screen.getByRole("button", { name: "Tester" }));
  expect(await screen.findByRole("status")).toHaveProperty("textContent", "1 outil : read");
});

test("a late test result does not show under another server", async () => {
  const { api } = await import("../../lib/api");
  let answer: (tools: never[]) => void = () => {};
  vi.mocked(api.mcpListTools).mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)));
  const servers = [
    { name: "a", command: "x", args: [], env: {}, enabled: true },
    { name: "b", command: "y", args: [], env: {}, enabled: true },
  ];
  const draft = { tools: { disabled: [], mcp_servers: servers } } as unknown as Config;
  render(<McpServers draft={draft} update={() => {}} expert={false} />);
  fireEvent.click(screen.getByText("a"));
  fireEvent.click(screen.getByRole("button", { name: "Tester" }));
  fireEvent.click(screen.getByText("b"));
  await act(async () => answer([]));
  expect(screen.queryByRole("status")).toBeNull();
});
