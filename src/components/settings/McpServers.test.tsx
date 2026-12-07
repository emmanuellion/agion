// @vitest-environment jsdom
import { useState } from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { Config } from "../../lib/types";
import { McpServers } from "./McpServers";
import { splitCommand } from "./McpServerForm";

vi.mock("../../lib/api", () => ({
  api: {
    mcpListTools: vi.fn(async () => [
      { server: "fs", tool: "read", name: "mcp__fs__read", description: "", read_only: true },
    ]),
    mcpAuthStatus: vi.fn(async () => ({})),
    mcpConnect: vi.fn(async () => ({ connected: true, renewable: true })),
  },
  errorMessage: String,
}));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));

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
  fireEvent.click(screen.getByRole("button", { name: /^Autre serveur local/ }));
  fireEvent.change(screen.getByLabelText(/^Nom/), { target: { value: "fs" } });
  fireEvent.change(screen.getByLabelText(/^Commande/), {
    target: { value: 'npx -y @modelcontextprotocol/server-filesystem "C:\Mes documents"' },
  });
  fireEvent.change(screen.getByLabelText(/^Variables/), {
    target: { value: "TOKEN=abc\nignorée" },
  });
  expect(latest.tools.mcp_servers).toHaveLength(1);
  expect(latest.tools.mcp_servers[0]).toMatchObject({
    name: "fs",
    transport: "stdio",
    command: "npx",
    args: ["-y", "@modelcontextprotocol/server-filesystem", "C:\Mes documents"],
    env: { TOKEN: "abc" },
    preset: "custom-stdio",
    enabled: true,
  });
  fireEvent.click(screen.getByRole("button", { name: "Tester" }));
  expect(await screen.findByRole("status")).toHaveProperty("textContent", "1 outil : read");
});

test("a late test result does not show under another server", async () => {
  const { api } = await import("../../lib/api");
  let answer: (tools: never[]) => void = () => {};
  vi.mocked(api.mcpListTools).mockImplementationOnce(
    () => new Promise((resolve) => (answer = resolve)),
  );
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

test("a Google service reuses the client already entered, then signs in", async () => {
  const { api } = await import("../../lib/api");
  const gmail = {
    name: "gmail",
    transport: "http",
    command: "",
    args: [],
    env: {},
    headers: {},
    preset: "gmail",
    enabled: true,
    url: "https://gmailmcp.googleapis.com/mcp/v1self",
    auth: {
      kind: "oauth",
      token: "",
      client_id: "id-1",
      client_secret: "s-1",
      scopes: [],
      issuer: "https://accounts.google.com",
    },
  };
  const CONFIG = { tools: { disabled: [], mcp_servers: [gmail] } } as unknown as Config;
  let latest: Config = CONFIG;
  function Host() {
    const [draft, setDraft] = useState<Config>(CONFIG);
    latest = draft;
    return <McpServers draft={draft} update={(change) => setDraft(change)} expert={false} />;
  }
  render(<Host />);
  fireEvent.click(screen.getByRole("button", { name: "Ajouter un serveur MCP" }));
  fireEvent.click(screen.getByRole("button", { name: /^Google Agenda/ }));
  const agenda = latest.tools.mcp_servers[1];
  expect(agenda).toMatchObject({ name: "agenda", transport: "http", preset: "google-calendar" });
  expect(agenda.auth).toMatchObject({ kind: "oauth", client_id: "id-1", client_secret: "s-1" });
  expect(agenda.auth.scopes).toContain("https://www.googleapis.com/auth/calendar.events");
  fireEvent.click(screen.getByRole("button", { name: "Se connecter à Google" }));
  await act(async () => {});
  expect(api.mcpConnect).toHaveBeenCalledWith(agenda);
});

test("one Google sign-in asks for the scopes of every service sharing the client", async () => {
  const { api } = await import("../../lib/api");
  vi.mocked(api.mcpConnect).mockClear();
  const google = (name: string, preset: string, scopes: string[]) => ({
    name,
    transport: "http",
    command: "",
    args: [],
    env: {},
    headers: {},
    preset,
    enabled: true,
    url: `https://${name}mcp.googleapis.com/mcp/v1self`,
    auth: {
      kind: "oauth",
      token: "",
      client_id: "id-1",
      client_secret: "s-1",
      scopes,
      issuer: "https://accounts.google.com",
    },
  });
  const servers = [
    google("gmail", "gmail", ["https://www.googleapis.com/auth/gmail.readonly"]),
    google("agenda", "google-calendar", ["https://www.googleapis.com/auth/calendar.events"]),
  ];
  const draft = { tools: { disabled: [], mcp_servers: servers } } as unknown as Config;
  render(<McpServers draft={draft} update={() => {}} expert={false} />);
  fireEvent.click(screen.getByText("agenda"));
  expect(screen.getByText("Une seule connexion pour gmail, agenda")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Se connecter à Google" }));
  await act(async () => {});
  const sent = vi.mocked(api.mcpConnect).mock.calls[0][0];
  expect(sent.name).toBe("agenda");
  expect(sent.auth.scopes).toEqual(
    expect.arrayContaining([
      "https://www.googleapis.com/auth/gmail.readonly",
      "https://www.googleapis.com/auth/calendar.events",
    ]),
  );
});
