// @vitest-environment jsdom
import { useState, type ComponentType } from "react";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Config } from "../../lib/types";
import { testConfig } from "../../lib/testConfig";
import { choose } from "../../lib/testSelect";
import type { TabProps } from "./fields";
import { CustomAgents } from "./CustomAgents";
import { MemoryTab } from "./MemoryTab";
import { PermissionsTab } from "./PermissionsTab";
import { Phone } from "./Phone";
import { RulesTab } from "./RulesTab";
import { SkillsTab } from "./SkillsTab";
import { ToolList } from "./ToolList";
import { ToolsTab } from "./ToolsTab";

let backend: Record<string, unknown> = {};
const calls: [string, unknown][] = [];
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (name: string, args: unknown) => {
    calls.push([name, args]);
    const answer = backend[name];
    if (answer instanceof Error) throw answer.message;
    return answer;
  }),
}));

let draft: Config;
/** A tab over settings that really change. */
function show(Tab: ComponentType<TabProps>, start: Config = testConfig) {
  function Host() {
    const [config, setConfig] = useState(start);
    draft = config;
    return <Tab draft={config} update={setConfig} expert />;
  }
  render(<Host />);
}
const agent = (change: Partial<Config["agent"]>): Config => ({
  ...testConfig,
  agent: { ...testConfig.agent, ...change },
});
const click = (name: string | RegExp) => fireEvent.click(screen.getByRole("button", { name }));
const type = (label: string | RegExp, value: string) =>
  fireEvent.change(screen.getByLabelText(label), { target: { value } });

beforeEach(() => {
  backend = {};
  calls.length = 0;
});
afterEach(cleanup);

test("a subagent is made, described, then removed", () => {
  show((props) => <CustomAgents {...props} apiModels={{}} />);
  click("Ajouter un subagent");
  type("Nom", "relecteur");
  type(/^Consignes/, "Cherche les bugs.");
  choose(screen.getByLabelText("Effort"), "High");
  fireEvent.click(screen.getByLabelText(/Peut modifier/));
  expect(draft.agent.custom_agents).toEqual([
    expect.objectContaining({
      name: "relecteur",
      prompt: "Cherche les bugs.",
      effort: "high",
      write: true,
    }),
  ]);
  click("Supprimer");
  expect(draft.agent.custom_agents).toEqual([]);
});

test("the phone shows its code once saved, and changes its link", async () => {
  backend.phone_status = { url: "http://192.168.1.2:18790/#abc", qr: ["10", "01"], error: null };
  show(Phone, { ...testConfig, phone: { enabled: true, token: "abc" } });
  await screen.findByRole("img", { name: /QR code/ });
  expect(screen.getByText("http://192.168.1.2:18790/#abc")).toBeTruthy();
  click("Changer le lien");
  expect(draft.phone).toEqual({ enabled: true, token: "" });
  expect(screen.queryByRole("img", { name: /QR code/ })).toBeNull();
});

test("the phone is off at first, and says why it cannot open", async () => {
  backend.phone_status = new Error("Cet ordinateur n'est sur aucun réseau.");
  show(Phone, { ...testConfig, phone: { enabled: false, token: "" } });
  expect(calls).toEqual([]);
  fireEvent.click(screen.getByLabelText(/Suivre l'agent depuis/));
  await screen.findByText("Cet ordinateur n'est sur aucun réseau.");
});

test("the approval mode and the limits are changed", () => {
  show(PermissionsTab, agent({ sandbox_enabled: false }));
  fireEvent.click(screen.getByRole("radio", { name: /Sans validation/ }));
  fireEvent.click(screen.getByLabelText(/Mode restreint/));
  fireEvent.click(screen.getByLabelText(/Sandbox de Claude Code/));
  expect(draft.agent).toMatchObject({
    approval_mode: "auto_all",
    restrict_to_workspace: true,
    sandbox_agents: true,
  });
  expect(screen.getByLabelText(/Autres dossiers accessibles/)).toBeTruthy();
});

test("the rules are grouped by folder, found, and taken back one by one or together", () => {
  const rule = (label: string, folder: string) => ({ tool: "run", target: label, label, folder });
  const many = Array.from({ length: 8 }, (_, index) => rule(`npm run ${index}`, "/a"));
  show(
    RulesTab,
    agent({ always_allow: [...many, rule("git status", "/b"), rule("git log", "/b")] }),
  );
  expect([...document.querySelectorAll("summary")].map((line) => line.textContent)).toEqual([
    "/a8",
    "/b2",
  ]);
  click("Ne plus toujours autoriser git log");
  expect(draft.agent.always_allow).toHaveLength(9);
  // Only what the search found goes, and it is open.
  type("Rechercher une action ou un dossier", "npm");
  expect(document.querySelectorAll("details[open]")).toHaveLength(1);
  click("Retirer les résultats");
  expect(draft.agent.always_allow.map((item) => item.label)).toEqual(["git status"]);
});

test("a tool is turned off, and one without its capability says so", async () => {
  const tool = { description: "", risk: "read", group: "files", requires: null };
  backend.list_tools = [
    { ...tool, name: "read_file" },
    { ...tool, name: "run_command", group: "code", requires: "shell" },
  ];
  show(
    (props) => (
      <>
        <ToolsTab {...props} />
        <ToolList {...props} />
      </>
    ),
    agent({ shell_enabled: false }),
  );
  fireEvent.click(await screen.findByLabelText(/^read_file/));
  expect(draft.tools.disabled).toContain("read_file");
  const shell = () => screen.getByLabelText(/^run_command/) as HTMLInputElement;
  expect(shell().disabled).toBe(true);
  fireEvent.click(screen.getByLabelText(/Commandes shell/));
  expect(draft.agent.shell_enabled && !shell().disabled).toBe(true);
});

test("a skill is made, turned on, then removed with its setting", async () => {
  const skill = { id: "s", name: "Relire", description: "", instructions: "", builtin: false };
  backend.list_skills = [skill];
  backend.save_skill = skill;
  show(SkillsTab);
  fireEvent.click(await screen.findByLabelText(/Relire/));
  expect(draft.agent.enabled_skills).toEqual(["s"]);
  click("Modifier");
  type(/^Instruction/, "Relis deux fois.");
  click("Enregistrer le skill");
  await screen.findByRole("button", { name: "Créer un skill" });
  expect(calls).toContainEqual([
    "save_skill",
    { skill: { ...skill, instructions: "Relis deux fois." } },
  ]);
  click("Modifier");
  click("Supprimer");
  await waitFor(() => expect(draft.agent.enabled_skills).toEqual([]));
});

test("a new skill is on at once, and its id comes from its name", async () => {
  backend.list_skills = [];
  backend.save_skill = { id: "build-and-replace" };
  show(SkillsTab);
  click("Créer un skill");
  type("Nom", "build-and-replace");
  click("Enregistrer le skill");
  await waitFor(() => expect(draft.agent.enabled_skills).toEqual(["build-and-replace"]));
  expect(calls).toContainEqual([
    "save_skill",
    { skill: expect.objectContaining({ id: "", name: "build-and-replace" }) },
  ]);
});

test("the skills of another agent are imported, and a refusal is told", async () => {
  const found = (name: string, imported = false) => ({
    name,
    description: "",
    path: `/x/${name}`,
    imported,
  });
  backend.list_skills = [];
  backend.import_skill = { id: "pdf" };
  backend.list_other_skills = [
    {
      name: "Claude Code",
      folder: "~/.claude-perso",
      skills: [found("pdf"), found("docx"), found("xlsx", true)],
    },
  ];
  show(SkillsTab);
  await screen.findByText("Importer les 2 skills");
  expect(screen.queryByRole("button", { name: "Importer xlsx", hidden: true })).toBeNull();
  fireEvent.click(screen.getByText("Importer les 2 skills"));
  await waitFor(() =>
    expect(calls.filter(([name]) => name === "import_skill")).toEqual([
      ["import_skill", { path: "/x/pdf" }],
      ["import_skill", { path: "/x/docx" }],
    ]),
  );
  // Switched on without a click, and once.
  expect(draft.agent.enabled_skills).toEqual(["pdf"]);
  backend.import_skill = new Error("trop long");
  await waitFor(() =>
    expect((screen.getByLabelText("Importer pdf") as HTMLButtonElement).disabled).toBe(false),
  );
  fireEvent.click(screen.getByLabelText("Importer pdf"));
  await screen.findByText("trop long");
});

test("a memory is read, changed and forgotten", async () => {
  backend.list_memories = [{ name: "style", title: "Style", size: 4, updated_at: 0 }];
  backend.read_memory = "court";
  render(<MemoryTab />);
  fireEvent.click(await screen.findByRole("button", { name: /Style/ }));
  expect(((await screen.findByLabelText("Contenu")) as HTMLTextAreaElement).value).toBe("court");
  type("Contenu", "très court");
  click("Enregistrer la note");
  await screen.findByRole("button", { name: "Ajouter une note" });
  expect(calls).toContainEqual(["save_memory", { name: "style", content: "très court" }]);
  // A refusal keeps the note open, with the reason.
  backend.delete_memory = new Error("note verrouillée");
  click(/Style/);
  await screen.findByLabelText("Contenu");
  click("Oublier");
  await screen.findByText("note verrouillée");
  expect(screen.getByLabelText("Contenu")).toBeTruthy();
});
