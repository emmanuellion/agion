import { useEffect, useRef, useState } from "react";
import {
  Blocks,
  BookOpen,
  Bot,
  Brain,
  CalendarClock,
  Cloud,
  Cpu,
  Eye,
  Globe,
  Mic,
  Palette,
  PenLine,
  Plug,
  Search,
  Settings2,
  ShieldCheck,
  SlidersHorizontal,
  Webhook,
  Wrench,
  X,
  type LucideIcon,
} from "lucide-react";
import type { ApiProbe, AppInfo, Config, ModelCandidate, SettingsTab } from "../../lib/types";
import { cn } from "../../lib/format";
import { chosenLanguage, language } from "../../lib/i18n";
import { modelsTab } from "../../lib/models";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { Dialog } from "../ui/Dialog";
import { AgentTab } from "./AgentTab";
import { AppearanceTab } from "./AppearanceTab";
import { GeneralTab } from "./GeneralTab";
import { HooksTab } from "./HooksTab";
import { InstructionsTab } from "./InstructionsTab";
import { McpServers } from "./McpServers";
import { ModelsTab } from "./ModelsTab";
import { MemoryTab } from "./MemoryTab";
import { PermissionsTab } from "./PermissionsTab";
import { PluginsTab } from "./PluginsTab";
import { ReviewTab } from "./ReviewTab";
import { SkillsTab } from "./SkillsTab";
import { SubagentModels } from "./SubagentModels";
import { TasksTab } from "./TasksTab";
import { ToolsTab } from "./ToolsTab";
import { VoiceTab } from "./VoiceTab";
import { WebTab } from "./WebTab";
import { Toggle, type TabProps } from "./fields";
import { searchSettings, type SettingEntry } from "./searchIndex";
import { useSettingsDraft } from "./useSettingsDraft";

/** The nav: each page with, under its title, what it is for in plain words. */
const GROUPS: Array<{ title: string; tabs: Array<[SettingsTab, string, LucideIcon, string]> }> = [
  {
    title: "Application",
    tabs: [
      [
        "general",
        "Général",
        Settings2,
        "La langue, le démarrage d'Agion, ses sons et ses mises à jour.",
      ],
      [
        "appearance",
        "Apparence",
        Palette,
        "Les couleurs, la largeur du texte et l'écran d'accueil.",
      ],
      ["voice", "Voix", Mic, "Dicter tes demandes, et écouter les réponses."],
    ],
  },
  {
    title: "Model",
    tabs: [
      [
        "models",
        "Models",
        Cpu,
        "Le model est l'IA qui te répond. Choisis-le ici : en ligne avec une API key, ou installé sur cet ordinateur.",
      ],
      [
        "providers",
        "Providers",
        Cloud,
        "Les comptes qui donnent accès à plusieurs models d'un coup, comme ton abonnement Claude, ChatGPT ou OpenRouter.",
      ],
      [
        "agent",
        "Réponses et limites",
        SlidersHorizontal,
        "Combien le model réfléchit, jusqu'où il va, et ce qui se passe quand ton usage est épuisé.",
      ],
      [
        "subagents",
        "Subagents",
        Bot,
        "Les assistants à qui l'agent confie une partie du travail, et les models qu'ils ont le droit d'utiliser.",
      ],
      [
        "review",
        "Relecture",
        Eye,
        "La preuve de ce que dit l'agent, et un autre model qui relit ses changements.",
      ],
    ],
  },
  {
    title: "Personnalisation",
    tabs: [
      [
        "instructions",
        "Instructions",
        PenLine,
        "Ce que l'agent doit savoir de toi et comment il doit te répondre.",
      ],
      ["memory", "Mémoire", Brain, "Ce que l'agent garde d'une conversation à l'autre."],
      [
        "skills",
        "Skills",
        BookOpen,
        "Des méthodes toutes prêtes que l'agent suit pour un type de travail.",
      ],
    ],
  },
  {
    title: "Ce que l'agent peut faire",
    tabs: [
      [
        "permissions",
        "Dossiers et autorisations",
        ShieldCheck,
        "Où l'agent travaille, et ce qu'il doit te demander avant d'agir.",
      ],
      ["tools", "Tools", Wrench, "Les outils que l'agent peut utiliser sur cet ordinateur."],
      ["web", "Web", Globe, "La recherche et la lecture de pages sur internet."],
    ],
  },
  {
    title: "Extensions et automatismes",
    tabs: [
      ["plugins", "Plugins", Blocks, "Des fonctions à ajouter à Agion, ou à retirer."],
      [
        "mcp",
        "Serveurs MCP",
        Plug,
        "Pour relier l'agent à d'autres logiciels : GitHub, Gmail, Blender…",
      ],
      [
        "hooks",
        "Hooks",
        Webhook,
        "Des commandes lancées toutes seules quand l'agent modifie des fichiers : formatage, tests…",
      ],
      [
        "tasks",
        "Tâches planifiées",
        CalendarClock,
        "Des demandes que l'agent lance tout seul, à l'heure de ton choix.",
      ],
    ],
  },
];
const TABS = GROUPS.flatMap((group) => group.tabs);

/**
 * The pages that wait behind "Réglages avancés", each with what tells it is in
 * use: such a page stays in the nav, so what runs can always be seen and stopped.
 */
const ADVANCED: Partial<Record<SettingsTab, (config: Config) => boolean>> = {
  subagents: ({ agent }) => agent.custom_agents.length > 0 || agent.subagent_models.length > 0,
  review: ({ agent }) => Boolean(agent.reviewer) || agent.prove_answers === false,
  tools: ({ agent, tools }) => agent.computer_enabled || tools.disabled.length > 0,
  web: ({ tools }) => tools.web_provider !== "duckduckgo" || tools.allowed_domains.length > 0,
  plugins: ({ plugins }) => plugins.length > 0,
  mcp: ({ tools }) => tools.mcp_servers.length > 0,
  hooks: ({ agent }) => agent.hooks.length > 0,
  tasks: (config) => config.scheduled_tasks.length > 0,
};

interface Props {
  config: Config;
  initialTab: SettingsTab;
  models: ModelCandidate[];
  /** Models of each connection, by its id. */
  apiModels: Record<string, ApiProbe>;
  appInfo: AppInfo | null;
  onClose: () => void;
  /** Resolves with the config as stored, and whether the running local server must restart. */
  onSave: (config: Config) => Promise<{ config: Config; restart: boolean }>;
  onRefreshModels: () => Promise<void>;
  onOpenServer: () => void;
  onRestartServer: () => Promise<unknown>;
}

/** Edits a copy of the configuration. Nothing changes until "Enregistrer", which keeps the dialog open. */
export function SettingsDialog({
  config,
  initialTab,
  models,
  apiModels,
  appInfo,
  onClose,
  onSave,
  onRefreshModels,
  onOpenServer,
  onRestartServer,
}: Props) {
  const settings = useSettingsDraft(config, onSave, onRestartServer);
  const { draft, setDraft, dirty, saving, error, restart, restarting } = settings;
  // The texts are chosen at launch: a language saved since waits for a reload.
  const reload = !dirty && chosenLanguage(config.ui.language) !== language;
  const [tab, setTab] = useState(initialTab);
  const current = TABS.find(([id]) => id === tab);
  const expert = draft.ui.expert_mode;
  const props = { draft, update: setDraft, expert };
  const [confirmClose, setConfirmClose] = useState(false);
  const [query, setQuery] = useState("");
  const results = searchSettings(query);
  const shown = (id: SettingsTab) => expert || id === tab || (ADVANCED[id]?.(draft) ?? true);
  const groups = GROUPS.map((group) => ({
    ...group,
    tabs: group.tabs.filter(([id]) => shown(id)),
  })).filter((group) => group.tabs.length > 0);
  const hidden = TABS.filter(([id]) => !shown(id));
  /** The setting just picked in the search, to show once its tab is on screen. */
  const [sought, setSought] = useState<SettingEntry | null>(null);
  const content = useRef<HTMLDivElement>(null);
  /** The setting whose connection was opened to reach it: one try, never a loop. */
  const opened = useRef<SettingEntry | null>(null);
  const [lookAgain, setLookAgain] = useState(0);
  /** A setting is looked for from the start of its tab, not from the page open there. */
  const [visit, setVisit] = useState(0);

  const requestClose = () => (dirty ? setConfirmClose(true) : onClose());

  /** What every online connection has is shown on the one in use, in either page. */
  const tabOf = (entry: SettingEntry) =>
    entry.connection === "api" ? modelsTab(draft) : entry.tab;
  const openSetting = (entry: SettingEntry) => {
    setTab(tabOf(entry));
    setVisit((count) => count + 1);
    if (entry.expert && !expert) {
      setDraft((value) => ({ ...value, ui: { ...value.ui, expert_mode: true } }));
    }
    setQuery("");
    setSought(entry);
  };

  // Scrolls to the setting picked and marks it for a moment. Inside a
  // connection that is not open, that connection is opened first; when there
  // is none of its kind, the list of connections is shown instead.
  useEffect(() => {
    if (!sought) return;
    const labels = [
      ...(content.current?.querySelectorAll<HTMLElement>("h3, .field__label, .toggle__label") ??
        []),
    ];
    const named = (name?: string) => labels.find((label) => label.textContent?.trim() === name);
    const own = named(sought.label);
    if (!own && sought.connection && opened.current !== sought) {
      opened.current = sought;
      const kind = `[data-connection="${sought.connection}"]`;
      // The one in use rather than the first of its kind.
      const connection =
        content.current?.querySelector<HTMLElement>(`${kind}[aria-current="true"]`) ??
        content.current?.querySelector<HTMLElement>(kind);
      if (connection) {
        connection.click();
        setLookAgain((count) => count + 1);
        return;
      }
    }
    const label = own ?? named(sought.anchor);
    const row = label?.closest<HTMLElement>(".field, .toggle, .section") ?? label;
    if (!row) return;
    // Absent from jsdom.
    row.scrollIntoView?.({ block: "center" });
    row.classList.add("is-sought");
    const timer = window.setTimeout(() => setSought(null), 2200);
    return () => {
      window.clearTimeout(timer);
      row.classList.remove("is-sought");
    };
  }, [sought, tab, expert, lookAgain]);

  return (
    <>
      <Dialog label="Réglages" onClose={requestClose} className="settings">
        <nav className="settings__nav" aria-label="Sections des réglages">
          <h2>Réglages</h2>
          <label className="settings__search">
            <Search size={14} aria-hidden />
            <input
              type="search"
              value={query}
              placeholder="Rechercher"
              aria-label="Rechercher un réglage"
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter" && results[0]) openSetting(results[0]);
                // Escape empties the search first; the dialog closes on the next one.
                if (event.key === "Escape" && query) {
                  event.stopPropagation();
                  setQuery("");
                }
              }}
            />
          </label>
          {query.trim() ? (
            <div className="settings__group" role="group" aria-label="Réglages trouvés">
              {results.length === 0 && <p className="settings__none">Aucun réglage trouvé.</p>}
              {results.map((entry) => (
                <button
                  type="button"
                  key={`${entry.tab} ${entry.label}`}
                  className="settings__result"
                  onClick={() => openSetting(entry)}
                >
                  {entry.label}
                  <span className="settings__result-tab">
                    {TABS.find(([id]) => id === tabOf(entry))?.[1]}
                    {entry.expert && ", avancé"}
                  </span>
                </button>
              ))}
            </div>
          ) : (
            groups.map((group) => (
              <div
                className="settings__group"
                role="group"
                aria-label={group.title}
                key={group.title}
              >
                <p className="settings__group-title">{group.title}</p>
                {group.tabs.map(([id, label, Icon]) => (
                  <button
                    type="button"
                    key={id}
                    className={cn("settings__tab", tab === id && "is-current")}
                    aria-current={tab === id}
                    onClick={() => setTab(id)}
                  >
                    <Icon size={16} strokeWidth={1.75} aria-hidden />
                    {label}
                  </button>
                ))}
              </div>
            ))
          )}
          <div className="settings__expert">
            <Toggle
              checked={expert}
              onChange={(expert_mode) =>
                setDraft((value) => ({
                  ...value,
                  ui: { ...value.ui, expert_mode },
                }))
              }
              label="Réglages avancés"
              description={hidden.length > 0 ? `${hidden.length} pages de plus` : undefined}
            />
          </div>
        </nav>

        <div className="settings__main">
          <button
            type="button"
            className="icon-button settings__close"
            onClick={requestClose}
            aria-label="Fermer les réglages"
          >
            <X size={16} aria-hidden />
          </button>
          <div className="settings__content" key={`${tab} ${visit}`} ref={content}>
            <h2 className="settings__title">{current?.[1]}</h2>
            <p className="settings__intro">{current?.[3]}</p>
            <TabContent
              tab={tab}
              props={props}
              models={models}
              apiModels={apiModels}
              appInfo={appInfo}
              onRefreshModels={onRefreshModels}
              onOpenServer={onOpenServer}
            />
          </div>
          <footer className="settings__footer">
            {error ? (
              <span className="form-error" role="alert">
                {error}
              </span>
            ) : (
              <span className="settings__notice" role="status">
                {restart
                  ? "Redémarre le serveur local pour appliquer ces réglages."
                  : reload &&
                    "Recharge Agion pour changer de langue. Les messages pas encore envoyés seront perdus."}
              </span>
            )}
            {reload && (
              <button type="button" className="button" onClick={() => window.location.reload()}>
                Recharger
              </button>
            )}
            {restart && (
              <button
                type="button"
                className="button"
                onClick={() => void settings.restartServer()}
                disabled={restarting}
              >
                {restarting ? "Redémarrage" : "Redémarrer le serveur"}
              </button>
            )}
            <span className="settings__saved" role="status">
              {settings.saved && "Enregistré"}
            </span>
            <button type="button" className="button" onClick={requestClose}>
              {dirty ? "Annuler" : "Fermer"}
            </button>
            <button
              type="button"
              className="button button--primary"
              onClick={() => void settings.save()}
              disabled={saving || !dirty}
              title="Ctrl+S"
            >
              {saving ? "Enregistrement" : "Enregistrer"}
            </button>
          </footer>
        </div>
      </Dialog>
      {confirmClose && (
        <ConfirmDialog
          request={{
            title: "Quitter sans enregistrer ?",
            body: "Les modifications non enregistrées seront perdues.",
            confirmLabel: "Quitter sans enregistrer",
            danger: true,
            onConfirm: onClose,
          }}
          onClose={() => setConfirmClose(false)}
        />
      )}
    </>
  );
}

/** The fields of the section on screen. */
function TabContent({
  tab,
  props,
  models,
  apiModels,
  appInfo,
  onRefreshModels,
  onOpenServer,
}: {
  tab: SettingsTab;
  props: TabProps;
  models: ModelCandidate[];
  apiModels: Record<string, ApiProbe>;
  appInfo: AppInfo | null;
  onRefreshModels: () => Promise<void>;
  onOpenServer: () => void;
}) {
  switch (tab) {
    case "models":
    case "providers":
      return (
        <ModelsTab
          {...props}
          providers={tab === "providers"}
          models={models}
          onRefreshModels={onRefreshModels}
          onOpenServer={onOpenServer}
        />
      );
    case "agent":
      return <AgentTab {...props} apiModels={apiModels} models={models} />;
    case "tools":
      return <ToolsTab {...props} />;
    case "subagents":
      return <SubagentModels {...props} apiModels={apiModels} />;
    case "mcp":
      return <McpServers {...props} />;
    case "review":
      return <ReviewTab {...props} apiModels={apiModels} />;
    case "hooks":
      return <HooksTab {...props} />;
    case "voice":
      return <VoiceTab {...props} />;
    case "instructions":
      return <InstructionsTab {...props} />;
    case "appearance":
      return <AppearanceTab {...props} />;
    case "web":
      return <WebTab {...props} />;
    case "skills":
      return <SkillsTab {...props} />;
    case "plugins":
      return <PluginsTab {...props} />;
    case "memory":
      return <MemoryTab />;
    case "tasks":
      return <TasksTab {...props} />;
    case "permissions":
      return <PermissionsTab {...props} />;
    case "general":
      return <GeneralTab {...props} appInfo={appInfo} />;
  }
}
