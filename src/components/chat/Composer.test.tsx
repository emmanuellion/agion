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
    listSkills: vi.fn(),
    findFiles: vi.fn(),
    previewFile: vi.fn(),
    gitState: vi.fn(),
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
      localModels={[]}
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

test("a message starting with a slash offers the enabled skills", async () => {
  const skills = [
    {
      id: "blender",
      name: "Blender",
      description: "Règles Blender",
      instructions: "",
      builtin: false,
    },
    {
      id: "redaction",
      name: "Rédaction claire",
      description: "Écrire",
      instructions: "",
      builtin: false,
    },
  ];
  vi.mocked(api.listSkills).mockResolvedValue(skills);
  vi.mocked(api.mcpListPrompts).mockResolvedValue({ prompts: [], errors: [] });
  vi.mocked(api.mcpListResources).mockResolvedValue({ resources: [], errors: [] });
  const onChange = vi.fn();
  const onSend = vi.fn();
  const config = { ...CONFIG, agent: { ...CONFIG.agent, enabled_skills: ["blender"] } };
  render(composer(false, { value: "/blen", onChange, onSend, config }));
  // Only the enabled skills are offered.
  expect(await screen.findByRole("option", { name: /blender/i })).toBeTruthy();
  expect(screen.queryByRole("option", { name: /redaction/i })).toBeNull();
  // Enter picks the highlighted skill instead of sending the message.
  fireEvent.keyDown(screen.getByLabelText("Message"), { key: "Enter" });
  expect(onChange).toHaveBeenCalledWith("/blender ");
  expect(onSend).not.toHaveBeenCalled();
});

test("a skill imported after a first opening is offered, and the arrows keep it in view", async () => {
  const skill = { id: "pdf", name: "pdf", description: "", instructions: "", builtin: false };
  vi.mocked(api.listSkills).mockResolvedValue([]);
  const { rerender } = render(composer(false, { value: "/" }));
  await screen.findByRole("option", { name: /\/plan/ });
  rerender(composer(false, { value: "" }));
  vi.mocked(api.listSkills).mockResolvedValue([skill]);
  const config = { ...CONFIG, agent: { ...CONFIG.agent, enabled_skills: ["pdf"] } };
  rerender(composer(false, { value: "/", config }));
  const last = await screen.findByRole("option", { name: /\/pdf/ });
  const seen = vi.fn();
  last.scrollIntoView = seen;
  // Up from the first goes to the last, below the visible rows.
  fireEvent.keyDown(screen.getByLabelText("Message"), { key: "ArrowUp" });
  expect(last.getAttribute("aria-selected")).toBe("true");
  expect(seen).toHaveBeenCalledWith({ block: "nearest" });
});

test("the slash menu offers /plan and the MCP prompts with their server", async () => {
  vi.mocked(api.listSkills).mockResolvedValue([]);
  vi.mocked(api.mcpListPrompts).mockResolvedValue({
    prompts: [
      {
        server: "docs",
        name: "resume",
        title: "Résumer",
        description: "Résume un texte",
        arguments: [],
      },
    ],
    errors: [],
  });
  vi.mocked(api.mcpListResources).mockResolvedValue({ resources: [], errors: [] });
  const config = {
    ...CONFIG,
    tools: { ...CONFIG.tools, mcp_servers: [{ name: "docs", enabled: true } as never] },
  };
  render(composer(false, { value: "/", onChange: vi.fn(), config }));
  expect(await screen.findByRole("option", { name: /\/plan.*Agent/ })).toBeTruthy();
  expect(await screen.findByRole("option", { name: /Résumer.*MCP docs/ })).toBeTruthy();
});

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

test("an image joined to the message shows a small picture of it", async () => {
  vi.mocked(api.previewFile).mockResolvedValue({
    name: "photo.png",
    path: "/data/a/photo.png",
    kind: "image",
    content: "data:image/png;base64,AAAA",
    size: 4,
    truncated: false,
  });
  const file = { name: "photo.png", path: "/data/a/photo.png", size: 4, image: true };
  const { container } = render(composer(false, { attachments: [file], sessionId: "a" }));
  await waitFor(() => expect(container.querySelector("img.attachment__thumb")).toBeTruthy());
  expect(container.querySelector("img.attachment__thumb")?.getAttribute("src")).toBe(
    "data:image/png;base64,AAAA",
  );
  expect(api.previewFile).toHaveBeenCalledWith("/data/a/photo.png", "a");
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

test("the MCP prompts and resources are offered by the slash menu, with their server", async () => {
  const server = { name: "docs", enabled: true } as Config["tools"]["mcp_servers"][number];
  const config = { ...CONFIG, tools: { ...CONFIG.tools, mcp_servers: [server] } };
  const onChange = vi.fn();
  vi.mocked(api.listSkills).mockResolvedValue([]);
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
  const { rerender } = render(composer(false, { config, onChange, onAttachData, value: "/bon" }));
  // The prompt is offered with its server, and picked with Enter.
  expect(await screen.findByRole("option", { name: /Bonjour.*MCP docs/ })).toBeTruthy();
  fireEvent.keyDown(screen.getByLabelText("Message"), { key: "Enter" });
  await waitFor(() => expect(onChange).toHaveBeenCalledWith("Dis bonjour."));

  // A resource is joined the way a pasted file is.
  rerender(composer(false, { config, onChange, onAttachData, value: "/gui" }));
  fireEvent.mouseDown(await screen.findByRole("option", { name: /Guide.*MCP docs/ }));
  await waitFor(() => expect(onAttachData).toHaveBeenCalledWith("Guide.md", "IyBHdWlkZQ=="));
});

test("the border of the box says where the agent works, and nothing for a free talk", async () => {
  vi.mocked(api.gitState).mockResolvedValue({ branch: "main", changed: 7 });
  const extra = {
    sessionId: "a",
    workspace: "C:\\projets\\omp-irc",
    title: "Analyse",
    context: { tokens: 19_000, budget: 1_000_000 },
  };
  const { rerender } = render(composer(false, extra));
  expect(await screen.findByText("main")).toBeTruthy();
  expect(screen.getByText("+7")).toBeTruthy();
  expect(screen.getByText("omp-irc")).toBeTruthy();
  expect(screen.getByText("Analyse")).toBeTruthy();
  expect(screen.getByRole("img", { name: /^Context/ }).textContent).toMatch(/^2 % \/ 1\sM$/);

  rerender(composer(false, { ...extra, workspace: null }));
  expect(screen.queryByText("omp-irc")).toBeNull();
  expect(screen.queryByText("main")).toBeNull();
});

test("an @ offers the files of the project and puts the path at the caret", async () => {
  vi.mocked(api.findFiles).mockResolvedValue(["src/app.ts", "docs/mon plan.md"]);
  const onChange = vi.fn();
  const extra = { sessionId: "s", workspace: "C:/p", onChange };
  const { rerender } = render(composer(false, extra));
  const box = screen.getByLabelText("Message") as HTMLTextAreaElement;
  const type = (value: string, caret: number) => {
    fireEvent.change(box, { target: { value, selectionStart: caret, selectionEnd: caret } });
    rerender(composer(false, { ...extra, value }));
    box.setSelectionRange(caret, caret);
    fireEvent.select(box);
  };
  // The address of someone is not a file.
  type("moi@pl", 6);
  type("Lis @pl et résume", 7);
  await screen.findByRole("listbox", { name: "Fichiers du projet" });
  expect(api.findFiles).toHaveBeenCalledTimes(1);
  expect(api.findFiles).toHaveBeenCalledWith("s", "pl");
  fireEvent.keyDown(box, { key: "ArrowDown" });
  fireEvent.keyDown(box, { key: "Enter" });
  expect(onChange).toHaveBeenLastCalledWith('Lis @"docs/mon plan.md" et résume');
});
