// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { Config } from "../../lib/types";
import { api } from "../../lib/api";
import { testConfig } from "../../lib/testConfig";
import { Composer } from "./Composer";

vi.mock("../../lib/api", () => ({
  api: {
    mcpListPrompts: vi.fn(),
    mcpGetPrompt: vi.fn(),
    mcpListResources: vi.fn(),
    mcpReadResource: vi.fn(),
  },
  errorMessage: String,
}));

afterEach(cleanup);

const CONFIG = testConfig;

function composer(running: boolean, extra: Partial<Parameters<typeof Composer>[0]> = {}) {
  return (
    <Composer
      value=""
      onChange={() => {}}
      onSend={() => {}}
      onStop={() => {}}
      running={running}
      blocked={null}
      notice={null}
      config={CONFIG}
      onAgentChange={() => {}}
      apiModels={{}}
      onModelChange={() => {}}
      onOpenSettings={() => {}}
      context={null}
      elsewhere={null}
      onOpenSession={() => {}}
      attachments={[]}
      onAttachFiles={() => {}}
      onAttachData={() => {}}
      onRemoveAttachment={() => {}}
      dropping={false}
      onError={() => {}}
      {...extra}
    />
  );
}

test("the composer takes the focus back when a run ends and nothing holds it", () => {
  const { rerender } = render(composer(true));
  (document.activeElement as HTMLElement | null)?.blur();
  rerender(composer(false));
  expect(document.activeElement).toBe(screen.getByLabelText("Message"));
});

test("the composer leaves the focus in another field when a run ends", () => {
  const search = document.createElement("input");
  document.body.append(search);
  const { rerender } = render(composer(true));
  search.focus();
  rerender(composer(false));
  expect(document.activeElement).toBe(search);
  search.remove();
});

test("the composer does not take the focus while a dialog is open", () => {
  const dialog = document.createElement("div");
  dialog.setAttribute("role", "dialog");
  document.body.append(dialog);
  const { rerender } = render(composer(true));
  (document.activeElement as HTMLElement | null)?.blur();
  rerender(composer(false));
  expect(document.activeElement).not.toBe(screen.getByLabelText("Message"));
  dialog.remove();
});

test("a run in another conversation is named, with a way to go there, and blocks sending", () => {
  const onOpenSession = vi.fn();
  render(
    composer(false, {
      value: "Bonjour",
      elsewhere: { id: "s2", title: "Rapport mensuel" },
      onOpenSession,
    }),
  );
  expect(screen.getByRole("status").textContent).toContain("« Rapport mensuel »");
  expect((screen.getByLabelText("Envoyer") as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "Voir la conversation" }));
  expect(onOpenSession).toHaveBeenCalledWith("s2");
});

test("a joined file alone can be sent, and its chip removes it", () => {
  const onSend = vi.fn();
  const onRemoveAttachment = vi.fn();
  const file = { name: "rapport.pdf", path: "/data/a/rapport.pdf", size: 2048, image: false };
  render(composer(false, { attachments: [file], onSend, onRemoveAttachment }));
  const send = screen.getByLabelText("Envoyer") as HTMLButtonElement;
  expect(send.disabled).toBe(false);
  fireEvent.click(send);
  expect(onSend).toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Retirer rapport.pdf" }));
  expect(onRemoveAttachment).toHaveBeenCalledWith("/data/a/rapport.pdf");
});

test("during a run, a message can be sent to the agent and the run still be stopped", () => {
  const onSend = vi.fn();
  const { rerender } = render(composer(true, { onSend }));
  // Nothing typed: only the way to stop.
  expect(screen.getByRole("button", { name: "Arrêter" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Envoyer" })).toBeNull();

  rerender(composer(true, { onSend, value: "Et trie par date" }));
  fireEvent.keyDown(screen.getByLabelText("Message"), { key: "Enter" });
  fireEvent.click(screen.getByRole("button", { name: "Envoyer" }));
  expect(onSend).toHaveBeenCalledTimes(2);
  expect(screen.getByRole("button", { name: "Arrêter" })).toBeTruthy();
});

test("messages the run has not taken yet are listed as waiting", () => {
  render(composer(true, { queued: ["Et trie par date", "Pièces jointes"] }));
  const waiting = screen.getByRole("list", { name: "Messages en attente" });
  expect(waiting.textContent).toBe("En attenteEt trie par dateEn attentePièces jointes");
});

test("its own run is not a reason to wait, whatever generates elsewhere", () => {
  const onSend = vi.fn();
  render(
    composer(true, {
      onSend,
      value: "Suite",
      elsewhere: { id: "s2", title: "Rapport mensuel" },
    }),
  );
  expect(screen.queryByText(/Une réponse est en cours/)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Envoyer" }));
  expect(onSend).toHaveBeenCalledTimes(1);
});

test("what the MCP servers offer shows once a server is on: a prompt joins the draft, a resource the files", async () => {
  const { rerender } = render(composer(false));
  expect(screen.queryByRole("button", { name: "MCP" })).toBeNull();

  const server = { name: "docs", enabled: true } as Config["tools"]["mcp_servers"][number];
  const config = { ...CONFIG, tools: { ...CONFIG.tools, mcp_servers: [server] } };
  const onChange = vi.fn();
  vi.mocked(api.mcpListPrompts).mockResolvedValue({
    prompts: [
      { server: "docs", name: "bonjour", title: "Bonjour", description: "", arguments: [] },
    ],
    errors: [],
  });
  vi.mocked(api.mcpGetPrompt).mockResolvedValue("Dis bonjour.");
  vi.mocked(api.mcpListResources).mockResolvedValue({
    resources: [{ server: "docs", uri: "doc://guide", title: "Guide", description: "" }],
    errors: [],
  });
  vi.mocked(api.mcpReadResource).mockResolvedValue({ name: "Guide.md", data: "IyBHdWlkZQ==" });
  const onAttachData = vi.fn();
  rerender(composer(false, { config, onChange, onAttachData, value: "Contexte : réunion.  " }));
  fireEvent.click(screen.getByRole("button", { name: "MCP" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: /Bonjour/ }));
  // Added after what is already written, never in its place.
  await waitFor(() => expect(onChange).toHaveBeenCalledWith("Contexte : réunion.\n\nDis bonjour."));

  // A resource is joined the way a pasted file is.
  fireEvent.click(screen.getByRole("button", { name: "MCP" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: /Guide/ }));
  await waitFor(() => expect(onAttachData).toHaveBeenCalledWith("Guide.md", "IyBHdWlkZQ=="));
});
