// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { Config } from "../../lib/types";
import { api } from "../../lib/api";
import { noteModel } from "../../lib/recentModels";
import { testConfig } from "../../lib/testConfig";
import * as fileDrop from "../../hooks/useFileDrop";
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
      onOpenPath={() => {}}
      dropping={false}
      onError={() => {}}
      onVoiceNeed={() => {}}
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

test("a skill made with a drawn id is offered by its name", async () => {
  const skill = {
    id: "skill-myatotug",
    name: "Build and replace",
    description: "",
    instructions: "",
    builtin: false,
  };
  vi.mocked(api.listSkills).mockResolvedValue([skill]);
  vi.mocked(api.mcpListPrompts).mockResolvedValue({ prompts: [], errors: [] });
  vi.mocked(api.mcpListResources).mockResolvedValue({ resources: [], errors: [] });
  const onChange = vi.fn();
  const config = { ...CONFIG, agent: { ...CONFIG.agent, enabled_skills: [skill.id] } };
  render(composer(false, { value: "/build-and", onChange, config }));
  await screen.findByRole("option", { name: /\/build-and-replace/ });
  fireEvent.keyDown(screen.getByLabelText("Message"), { key: "Enter" });
  expect(onChange).toHaveBeenCalledWith("/build-and-replace ");
});

test("the skill a message calls is coloured, also inside a sentence", async () => {
  const skill = { id: "pdf", name: "pdf", description: "", instructions: "", builtin: false };
  vi.mocked(api.listSkills).mockResolvedValue([skill]);
  const config = { ...CONFIG, agent: { ...CONFIG.agent, enabled_skills: ["pdf"] } };
  // A draft brought back, with no menu opened first.
  const { container, rerender } = render(composer(false, { value: "/pdf lis ça", config }));
  await waitFor(() => expect(container.querySelector(".composer__call")?.textContent).toBe("/pdf"));
  rerender(composer(false, { value: "Avec /pdf, lis ça", config }));
  expect(container.querySelector(".composer__call")?.textContent).toBe("/pdf");
  rerender(composer(false, { value: "Lis /tmp/pdf", config }));
  expect(container.querySelector(".composer__call")).toBeNull();
  // Switched off: no longer a call.
  rerender(composer(false, { value: "/pdf lis ça" }));
  expect(container.querySelector(".composer__call")).toBeNull();
});

test("a slash inside a sentence offers the skills, and picking one keeps the rest", async () => {
  const skill = { id: "pdf", name: "pdf", description: "", instructions: "", builtin: false };
  vi.mocked(api.listSkills).mockResolvedValue([skill]);
  const config = { ...CONFIG, agent: { ...CONFIG.agent, enabled_skills: ["pdf"] } };
  const onChange = vi.fn();
  const { rerender } = render(composer(false, { value: "Lis ", config, onChange }));
  const box = screen.getByLabelText<HTMLTextAreaElement>("Message");
  const type = (value: string, caret: number) => {
    fireEvent.change(box, { target: { value, selectionStart: caret, selectionEnd: caret } });
    rerender(composer(false, { value, config, onChange }));
    box.setSelectionRange(caret, caret);
    fireEvent.select(box);
  };
  type("Lis /p ce fichier", 6);
  // Only the skills: a command acts on the whole message.
  const options = await screen.findAllByRole("option");
  expect(options).toHaveLength(1);
  fireEvent.keyDown(box, { key: "Enter" });
  expect(onChange).toHaveBeenLastCalledWith("Lis /pdf ce fichier");
  // A path, or a skill written in full: Enter sends.
  for (const text of ["Lis /tmp", "Lis /pdf"]) {
    type(text, text.length);
    expect(screen.queryByRole("option")).toBeNull();
  }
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
  render(
    composer(true, {
      queued: [
        { id: "1", text: "Et trie par date" },
        { id: "2", text: "Pièces jointes" },
      ],
    }),
  );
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
  await screen.findByRole("listbox", { name: "Fichiers et conversations" });
  expect(api.findFiles).toHaveBeenCalledTimes(1);
  expect(api.findFiles).toHaveBeenCalledWith("s", "pl");
  fireEvent.keyDown(box, { key: "ArrowDown" });
  fireEvent.keyDown(box, { key: "Enter" });
  expect(onChange).toHaveBeenLastCalledWith('Lis @"docs/mon plan.md" et résume');
});

test("an @ offers the other conversations, and the one picked leaves the text for the quotes", async () => {
  vi.mocked(api.findFiles).mockResolvedValue([]);
  const onChange = vi.fn();
  const onQuote = vi.fn();
  const references = [
    { id: "a", title: "Le serveur VPS", updated_at: 2, near: true },
    { id: "b", title: "Vacances d'été", updated_at: 3, near: false },
  ];
  // A free talk has no folder, and can refer to others all the same.
  const extra = { sessionId: "s", workspace: null, onChange, onQuote, references };
  const { rerender } = render(composer(false, extra));
  const box = screen.getByLabelText("Message") as HTMLTextAreaElement;
  const type = (value: string, caret: number) => {
    fireEvent.change(box, { target: { value, selectionStart: caret, selectionEnd: caret } });
    rerender(composer(false, { ...extra, value }));
    box.setSelectionRange(caret, caret);
    fireEvent.select(box);
  };
  const offered = () => screen.queryAllByRole("option").map((item) => item.textContent);
  type("@", 1);
  expect(offered()).toEqual([
    expect.stringContaining("Le serveur VPS"),
    expect.stringContaining("Vacances"),
  ]);
  expect(screen.getByText("Conversations du projet")).toBeTruthy();
  type("Comme @ete puis", 10);
  expect(offered()).toEqual([expect.stringContaining("Vacances")]);
  fireEvent.keyDown(box, { key: "Enter" });
  expect(onChange).toHaveBeenLastCalledWith("Comme puis");
  expect(onQuote).toHaveBeenCalledWith({
    id: "b",
    role: "user",
    text: "",
    session: { id: "b", title: "Vacances d'été" },
  });
  type("moi@serveur", 11);
  expect(offered()).toEqual([]);
});

test("recent models of the same name say which connection each one is from, and stay the same in every conversation", () => {
  const profile = CONFIG.model.profiles[0];
  const profiles = [
    { ...profile, id: "pro", name: "Compte pro", model: "opus" },
    { ...profile, id: "perso", name: "Compte perso", model: "opus" },
    { ...profile, id: "api", name: "Service", model: "sonnet" },
  ];
  const many = Array.from({ length: 9 }, (_, index) => `m${index}`);
  const probe = { models: many, context_windows: {}, text_only: [], messages_only: [] };
  for (const { id, model } of profiles) noteModel({ profile: id, model });
  const config = { ...CONFIG, model: { provider: "api", active_profile: "api", profiles } };
  const shown = (active_profile: string) =>
    composer(false, {
      config: { ...config, model: { ...config.model, active_profile } } as Config,
      apiModels: { api: { ...probe, latency_ms: 1 } },
    });
  const { container, rerender } = render(shown("api"));
  fireEvent.click(screen.getByTitle("Model"));
  const labels = () =>
    [...container.querySelectorAll(".menu__label")].map((item) => item.textContent);
  // The headings tell them apart lower down, and a name that is alone stays short.
  const expected = ["sonnet", "opus Compte perso", "opus Compte pro", "opus", "opus", "sonnet"];
  expect(labels().slice(0, 6)).toEqual(expected);
  // Another conversation, with another model: the same list, only the mark moves.
  rerender(shown("pro"));
  expect(labels().slice(0, 6)).toEqual(expected);
  const marked = [...container.querySelectorAll('.menu__item[aria-checked="true"]')];
  expect(marked.map((item) => item.textContent)).toEqual(["opus Compte pro", "opus"]);
  localStorage.clear();
});

test("an answer running elsewhere is only said once there is something to send", () => {
  const elsewhere = { id: "s2", title: "Rapport mensuel" };
  const { rerender } = render(composer(false, { elsewhere }));
  // It would move the messages of a conversation nobody touches.
  expect(screen.queryByRole("status")).toBeNull();
  rerender(composer(false, { elsewhere, value: "Bonjour" }));
  expect(screen.getByRole("status").textContent).toContain("« Rapport mensuel »");
});

test("a joined file shows in large when clicked, or opens with its application", async () => {
  const preview = { name: "f", path: "/f", content: "", size: 2048, truncated: false };
  vi.mocked(api.previewFile).mockResolvedValue({
    ...preview,
    name: "film.mp4",
    kind: "video",
    content: "data:video/mp4;base64,AAAA",
  });
  const onOpenPath = vi.fn();
  const onRemoveAttachment = vi.fn();
  const files = ["film.mp4", "budget.xlsx", "perdu.png"].map((name) => ({
    name,
    path: `/data/a/${name}`,
    size: 2048,
    image: false,
  }));
  render(composer(false, { attachments: files, sessionId: "a", onOpenPath, onRemoveAttachment }));
  const look = (name: string) =>
    fireEvent.click(screen.getByRole("button", { name: `Voir ${name} en grand` }));

  look("film.mp4");
  expect((await screen.findByLabelText("film.mp4", { selector: "video" })).tagName).toBe("VIDEO");
  expect(api.previewFile).toHaveBeenLastCalledWith("/data/a/film.mp4", "a");
  fireEvent.keyDown(window, { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();

  vi.mocked(api.previewFile).mockResolvedValue({ ...preview, kind: "other" });
  look("budget.xlsx");
  await screen.findByText(/Pas d'aperçu pour ce fichier/);
  fireEvent.click(screen.getByText("Ouvrir avec son application"));
  expect(onOpenPath).toHaveBeenCalledWith("/data/a/budget.xlsx");
  fireEvent.click(screen.getByRole("button", { name: "Fermer l'aperçu" }));

  vi.mocked(api.previewFile).mockRejectedValue("Fichier inaccessible");
  look("perdu.png");
  await screen.findByText("Fichier inaccessible");
  expect(onRemoveAttachment).not.toHaveBeenCalled();
});

test("Escape stops the agent, but not while files are dragged over the window", () => {
  const onStop = vi.fn();
  const dragging = vi.spyOn(fileDrop, "isDraggingFiles").mockReturnValue(true);
  render(composer(true, { onStop, focused: true }));
  fireEvent.keyDown(window, { key: "Escape" });
  expect(onStop).not.toHaveBeenCalled();

  dragging.mockReturnValue(false);
  fireEvent.keyDown(window, { key: "Escape" });
  expect(onStop).toHaveBeenCalledTimes(1);
  dragging.mockRestore();
});

test("the cache of a conversation is kept on demand, where the service allows it", () => {
  const onKeepWarm = vi.fn();
  const on = (base_url: string) =>
    ({
      ...CONFIG,
      model: {
        ...CONFIG.model,
        provider: "api",
        active_profile: "p",
        profiles: [{ id: "p", name: "p", model: "opus", base_url }],
      },
    }) as unknown as typeof CONFIG;
  const { unmount } = render(composer(false, { config: on("claude-code:"), onKeepWarm }));
  const button = screen.getByRole("button", { name: "Garder le cache", pressed: false });
  fireEvent.click(button);
  expect(onKeepWarm).toHaveBeenCalledWith(true);
  unmount();
  render(composer(false, { config: on("codex:"), onKeepWarm }));
  expect(screen.queryByRole("button", { name: "Garder le cache" })).toBeNull();
});
