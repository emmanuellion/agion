import { useEffect, useRef, useState, type CSSProperties } from "react";
import {
  Blocks,
  Bot,
  CalendarClock,
  ChartColumn,
  Check,
  Cpu,
  HardDrive,
  Mic,
  Palette,
  PenLine,
  Search,
  Server,
  Settings2,
  ShieldCheck,
  SlidersHorizontal,
  Wrench,
  X,
  type LucideIcon,
} from "lucide-react";
import type { ApiProbe, AppInfo, Config, ModelCandidate, SettingsTab } from "../../lib/types";
import { cn } from "../../lib/format";
import { REMOTE } from "../../lib/host";
import { chosenLanguage, language } from "../../lib/i18n";
import { modelsTab } from "../../lib/models";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { Dialog } from "../ui/Dialog";
import { AgentTab } from "./AgentTab";
import { AppearanceTab } from "./AppearanceTab";
import { AuditTab } from "./AuditTab";
import { GeneralTab } from "./GeneralTab";
import { HooksTab } from "./HooksTab";
import { InstructionsTab } from "./InstructionsTab";
import { LimitsTab } from "./LimitsTab";
import { McpServers } from "./McpServers";
import { ModelsTab } from "./ModelsTab";
import { MemoryTab } from "./MemoryTab";
import { PermissionsTab } from "./PermissionsTab";
import { PluginsTab } from "./PluginsTab";
import { RulesTab } from "./RulesTab";
import { ServerTab } from "./ServerTab";
import { SkillsTab } from "./SkillsTab";
import { StorageTab } from "./StorageTab";
import { SubagentModels } from "./SubagentModels";
import { TasksTab } from "./TasksTab";
import { ToolList } from "./ToolList";
import { ToolsTab } from "./ToolsTab";
import { UsageTab } from "./UsageTab";
import { VoiceTab } from "./VoiceTab";
import { WebTab } from "./WebTab";
import { Toggle, type TabProps } from "./fields";
import { searchSettings, type SettingEntry } from "./searchIndex";
import { useSettingsDraft } from "./useSettingsDraft";

/** One tab: its id, its name, what it is for in plain words, unless its first section says it. */
type Tab = [SettingsTab, string, string];
interface Page {
  title: string;
  icon: LucideIcon;
  /** More than one, and they stand in a row under the title. */
  tabs: Tab[];
  /** With a single tab on screen, the page takes its name. */
  single?: boolean;
}

/** The nav: few pages, each about one question, the rest in their tabs. */
const GROUPS: Array<{ title: string; pages: Page[] }> = [
  {
    title: "Application",
    pages: [
      {
        title: "Général",
        icon: Settings2,
        tabs: [
          ["general", "Général", "La langue, le démarrage d'Agion, ses sons et ses mises à jour."],
        ],
      },
      {
        title: "Apparence",
        icon: Palette,
        tabs: [
          [
            "appearance",
            "Apparence",
            "Les couleurs, la largeur du texte et ce qui s'affiche autour des conversations.",
          ],
        ],
      },
      {
        title: "Voix",
        icon: Mic,
        tabs: [
          [
            "voice",
            "Voix",
            REMOTE ? "Écouter les réponses." : "Dicter tes demandes, et écouter les réponses.",
          ],
        ],
      },
      {
        title: "Bilan d'usage",
        icon: ChartColumn,
        tabs: [
          [
            "usage",
            "Bilan d'usage",
            "Ce que tes conversations ont consommé, par jour, par projet et par model.",
          ],
        ],
      },
      {
        title: "Stockage",
        icon: HardDrive,
        tabs: [
          [
            "storage",
            "Stockage",
            "Ce qu'Agion garde sur cet ordinateur, et comment faire de la place.",
          ],
        ],
      },
      {
        title: "Serveur",
        icon: Server,
        tabs: [
          [
            "server",
            "Serveur",
            "Tes conversations sur tes autres ordinateurs, et l'accès de l'agent au serveur.",
          ],
        ],
      },
    ],
  },
  {
    title: "Agent",
    pages: [
      {
        title: "Models et providers",
        icon: Cpu,
        tabs: [
          [
            "models",
            "Models",
            "Le model est l'IA qui te répond. Choisis-le ici : en ligne avec une API key, ou installé sur cet ordinateur.",
          ],
          [
            "providers",
            "Providers",
            "Les comptes qui donnent accès à plusieurs models d'un coup, comme ton abonnement Claude, ChatGPT ou OpenRouter.",
          ],
        ],
      },
      {
        title: "Réponses et limites",
        icon: SlidersHorizontal,
        tabs: [
          [
            "agent",
            "Réponses",
            "Combien le model réfléchit, et ce qui est vérifié avant qu'il te rende son travail.",
          ],
          [
            "limits",
            "Limites",
            "Jusqu'où l'agent va, ce qu'il dépense, et ce qui se passe quand ton usage est épuisé.",
          ],
        ],
      },
      {
        title: "Instructions et mémoire",
        icon: PenLine,
        tabs: [
          [
            "instructions",
            "Instructions",
            "Ce que l'agent doit savoir de toi et comment il doit te répondre.",
          ],
          ["memory", "Mémoire", "Ce que l'agent garde d'une conversation à l'autre."],
        ],
      },
      {
        title: "Dossiers et autorisations",
        icon: ShieldCheck,
        tabs: [
          [
            "permissions",
            "Autorisations",
            "Où l'agent travaille, et ce qu'il doit te demander avant d'agir.",
          ],
          ["rules", "Toujours autorisé", "Ce que tu as accepté une fois pour toutes."],
          ["audit", "Journal d'audit", ""],
        ],
      },
      {
        title: "Tools et web",
        icon: Wrench,
        single: true,
        tabs: [
          ["tools", "Tools", "Les outils que l'agent peut utiliser sur cet ordinateur."],
          ["web", "Web", "La recherche et la lecture de pages sur internet."],
          ["toollist", "Liste détaillée", "Chaque tool, à proposer ou non au model."],
        ],
      },
      {
        title: "Subagents",
        icon: Bot,
        tabs: [
          [
            "subagents",
            "Subagents",
            "Les assistants à qui l'agent confie une partie du travail, et les models qu'ils ont le droit d'utiliser.",
          ],
        ],
      },
    ],
  },
  {
    title: "Extensions et automatismes",
    pages: [
      {
        title: "Skills, plugins et MCP",
        icon: Blocks,
        single: true,
        tabs: [
          [
            "skills",
            "Skills",
            "Des méthodes toutes prêtes que l'agent suit pour un type de travail.",
          ],
          ["plugins", "Plugins", "Des fonctions à ajouter à Agion, ou à retirer."],
          ["mcp", "Serveurs MCP", ""],
        ],
      },
      {
        title: "Tâches et hooks",
        icon: CalendarClock,
        single: true,
        tabs: [
          [
            "tasks",
            "Tâches planifiées",
            "Des demandes que l'agent lance tout seul, à l'heure de ton choix.",
          ],
          ["hooks", "Hooks", ""],
        ],
      },
    ],
  },
];
const PAGES = GROUPS.flatMap((group) => group.pages);
const pageOf = (id: SettingsTab) => PAGES.find((page) => page.tabs.some(([tab]) => tab === id))!;

/** « Réponses et limites › Limites », or the page alone when it has one tab. */
function placeOf(id: SettingsTab): string {
  const { title, tabs } = pageOf(id);
  return tabs.length > 1 ? `${title} › ${tabs.find(([tab]) => tab === id)![1]}` : title;
}

/**
 * The tabs that wait behind "Réglages avancés", each with what tells it is in
 * use: such a tab stays on screen, so what runs can always be seen and stopped.
 */
const ADVANCED: Partial<Record<SettingsTab, (config: Config) => boolean>> = {
  subagents: ({ agent }) => agent.custom_agents.length > 0 || agent.subagent_models.length > 0,
  rules: ({ agent }) => agent.always_allow.length > 0,
  audit: () => false,
  tools: ({ agent }) => agent.computer_enabled,
  toollist: ({ tools }) => tools.disabled.length > 0,
  web: ({ tools }) => tools.web_provider !== "duckduckgo" || tools.allowed_domains.length > 0,
  plugins: ({ plugins }) => plugins.length > 0,
  mcp: ({ tools }) => tools.mcp_servers.length > 0,
  hooks: ({ agent }) => agent.hooks.length > 0,
  tasks: (config) => config.scheduled_tasks.length > 0,
};

/**
 * The pages where one choice is made before going back to work: saving closes
 * the settings. The others are built up or tried little by little (lists,
 * colours, voice, connections): saving only says so. Ctrl+S never closes.
 */
const CLOSES = new Set<SettingsTab>([
  "general",
  "models",
  "agent",
  "limits",
  "instructions",
  "permissions",
]);

/** Whether the switch of the advanced settings is all that changed. */
const onlyExpert = (draft: Config, config: Config) =>
  JSON.stringify({ ...draft, ui: { ...draft.ui, expert_mode: config.ui.expert_mode } }) ===
  JSON.stringify(config);

interface Props {
  config: Config;
  initialTab: SettingsTab;
  models: ModelCandidate[];
  /** Models of each connection, by its id. */
  apiModels: Record<string, ApiProbe>;
  appInfo: AppInfo | null;
  /** `saved` when it closes by itself, once all is saved. */
  /** Label of the setting to show and mark in that tab. */
  initialSetting?: string | null;
  onClose: (saved?: boolean) => void;
  /** Resolves with the config as stored, and whether the running local server must restart. */
  onSave: (config: Config) => Promise<{ config: Config; restart: boolean }>;
  onRefreshModels: (everywhere?: boolean) => Promise<void>;
  onOpenServer: () => void;
  onRestartServer: () => Promise<unknown>;
  /** Conversations the passage to the server can be opened for. */
  sessions?: { id: string; title: string }[];
  currentId?: string | null;
}

/** Edits a copy of the configuration. Nothing changes until "Enregistrer". */
export function SettingsDialog({
  config,
  initialTab,
  initialSetting = null,
  models,
  apiModels,
  appInfo,
  onClose,
  onSave,
  onRefreshModels,
  onOpenServer,
  onRestartServer,
  sessions = [],
  currentId = null,
}: Props) {
  const settings = useSettingsDraft(config, onSave, onRestartServer);
  const { draft, setDraft, dirty, saving, error, restart, restarting } = settings;
  // The texts are chosen at launch: a language saved since waits for a reload.
  const reload = !dirty && chosenLanguage(config.ui.language) !== language;
  const [tab, setTab] = useState(initialTab);
  /** Side the tab on screen comes from: 1 right, -1 left, 0 for another page. */
  const [side, setSide] = useState(0);
  const show = (id: SettingsTab, from = 0) => {
    setTab(id);
    setSide(from);
  };
  const expert = draft.ui.expert_mode;
  const props = { draft, update: setDraft, expert };
  // A new language waits for a reload, offered here.
  const closes =
    CLOSES.has(tab) && !onlyExpert(draft, config) && chosenLanguage(draft.ui.language) === language;
  const save = async () => {
    if ((await settings.save()) && closes) onClose(true);
  };
  /** Nothing to save and nothing to say: the page takes the whole height. */
  const foot = dirty || saving || error || restart || reload || settings.saved;
  const [confirmClose, setConfirmClose] = useState(false);
  const [query, setQuery] = useState("");
  const results = searchSettings(query);
  const shown = (id: SettingsTab) => expert || id === tab || (ADVANCED[id]?.(draft) ?? true);
  const shownTabs = (page: Page) => page.tabs.filter(([id]) => shown(id));
  const groups = GROUPS.map((group) => ({
    ...group,
    pages: group.pages.filter((page) => shownTabs(page).length > 0),
  })).filter((group) => group.pages.length > 0);
  const nameOf = (page: Page) => {
    const tabs = shownTabs(page);
    return page.single && tabs.length === 1 ? tabs[0][1] : page.title;
  };
  const current = pageOf(tab);
  const tabs = shownTabs(current);
  const intro = tabs.find(([id]) => id === tab)?.[2];
  const hidden = PAGES.some((page) => shownTabs(page).length < page.tabs.length);
  /** The setting just picked in the search, to show once its tab is on screen. */
  const [sought, setSought] = useState<SettingEntry | null>(
    initialSetting ? { tab: initialTab, label: initialSetting } : null,
  );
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
    show(tabOf(entry));
    setVisit((count) => count + 1);
    if (entry.expert && !expert) {
      setDraft((value) => ({ ...value, ui: { ...value.ui, expert_mode: true } }));
    }
    setQuery("");
    setSought(entry);
  };

  // A tab is read from its top. Before the effect below, which may go further down.
  useEffect(() => {
    if (content.current) content.current.scrollTop = 0;
  }, [tab, visit]);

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
    // Folded, it would be marked out of sight.
    const fold = row.querySelector("details") ?? row.closest("details");
    if (fold?.contains(label!)) fold.open = true;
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
        <header className="settings__head">
          <h2>Réglages</h2>
          <button
            type="button"
            className="icon-button"
            onClick={requestClose}
            aria-label="Fermer les réglages"
          >
            <X size={16} aria-hidden />
          </button>
        </header>
        <nav className="settings__nav" aria-label="Sections des réglages">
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
                    {placeOf(tabOf(entry))}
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
                {group.pages.map((page) => (
                  <button
                    type="button"
                    key={page.title}
                    className={cn("settings__tab", page === current && "is-current")}
                    aria-current={page === current}
                    onClick={() => page !== current && show(shownTabs(page)[0][0])}
                  >
                    <page.icon size={16} strokeWidth={1.75} aria-hidden />
                    {nameOf(page)}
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
              description={hidden ? "Montre aussi les réglages techniques" : undefined}
            />
          </div>
        </nav>

        <div className="settings__main">
          <div className="settings__content" ref={content}>
            <h2 className="settings__title">{nameOf(current)}</h2>
            {tabs.length > 1 && (
              <Subtabs
                key={current.title}
                label={current.title}
                tabs={tabs}
                tab={tab}
                onPick={show}
              />
            )}
            <div
              className="settings__page"
              key={`${tab} ${visit}`}
              style={{ "--side": side } as CSSProperties}
            >
              {intro && <p className="settings__intro">{intro}</p>}
              <TabContent
                tab={tab}
                props={props}
                saved={config}
                sessions={sessions}
                currentId={currentId}
                models={models}
                apiModels={apiModels}
                appInfo={appInfo}
                onRefreshModels={onRefreshModels}
                onOpenServer={onOpenServer}
                onOpenSettings={show}
              />
            </div>
          </div>
          {foot && (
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
                {settings.saved && (
                  <>
                    <Check size={14} aria-hidden />
                    Enregistré
                  </>
                )}
              </span>
              <button type="button" className="button" onClick={requestClose}>
                {dirty ? "Annuler" : "Fermer"}
              </button>
              <button
                type="button"
                className="button button--primary"
                onClick={() => void save()}
                disabled={saving || !dirty}
                title={closes ? "Ctrl+S enregistre sans fermer" : "Ctrl+S"}
              >
                {saving
                  ? "Enregistrement"
                  : dirty && closes
                    ? "Enregistrer et fermer"
                    : "Enregistrer"}
              </button>
            </footer>
          )}
        </div>
      </Dialog>
      {confirmClose && (
        <ConfirmDialog
          request={{
            title: "Quitter sans enregistrer ?",
            body: "Les modifications non enregistrées seront perdues.",
            confirmLabel: "Quitter sans enregistrer",
            danger: true,
            onConfirm: () => onClose(),
          }}
          onClose={() => setConfirmClose(false)}
        />
      )}
    </>
  );
}

/** The tabs of a page. The line slides from the tab left to the one picked. */
function Subtabs({
  label,
  tabs,
  tab,
  onPick,
}: {
  label: string;
  tabs: Page["tabs"];
  tab: SettingsTab;
  onPick: (id: SettingsTab, from: number) => void;
}) {
  const current = useRef<HTMLButtonElement>(null);
  const [slide, setSlide] = useState<{ to: SettingsTab; style: CSSProperties } | null>(null);
  const pick = (id: SettingsTab, to: HTMLButtonElement) => {
    const from = current.current;
    if (!from || from === to) return;
    // On two rows, the line would cross the names.
    const sameRow = from.offsetTop === to.offsetTop && to.offsetWidth > 0;
    const style = {
      "--from": `${from.offsetLeft - to.offsetLeft}px`,
      "--stretch": from.offsetWidth / to.offsetWidth - 1,
    } as CSSProperties;
    setSlide(sameRow ? { to: id, style } : null);
    const place = (wanted: SettingsTab) => tabs.findIndex(([other]) => other === wanted);
    onPick(id, Math.sign(place(id) - place(tab)));
  };
  return (
    <div className="settings__subtabs" role="group" aria-label={label}>
      {tabs.map(([id, name]) => (
        <button
          type="button"
          key={id}
          ref={id === tab ? current : undefined}
          className={cn("settings__subtab", id === tab && "is-current")}
          style={slide?.to === id ? slide.style : undefined}
          aria-current={id === tab}
          onClick={(event) => pick(id, event.currentTarget)}
        >
          {name}
        </button>
      ))}
    </div>
  );
}

/** The fields of the section on screen. */
function TabContent({
  tab,
  props,
  saved,
  sessions,
  currentId,
  models,
  apiModels,
  appInfo,
  onRefreshModels,
  onOpenServer,
  onOpenSettings,
}: {
  tab: SettingsTab;
  props: TabProps;
  saved: Config;
  sessions: { id: string; title: string }[];
  currentId: string | null;
  models: ModelCandidate[];
  apiModels: Record<string, ApiProbe>;
  appInfo: AppInfo | null;
  onRefreshModels: (everywhere?: boolean) => Promise<void>;
  onOpenServer: () => void;
  onOpenSettings: (tab: SettingsTab) => void;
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
      return <AgentTab {...props} apiModels={apiModels} />;
    case "limits":
      return <LimitsTab {...props} apiModels={apiModels} models={models} />;
    case "rules":
      return <RulesTab {...props} />;
    case "audit":
      return <AuditTab />;
    case "toollist":
      return <ToolList {...props} />;
    case "tools":
      return <ToolsTab {...props} />;
    case "subagents":
      return <SubagentModels {...props} apiModels={apiModels} />;
    case "mcp":
      return <McpServers {...props} />;
    case "hooks":
      return <HooksTab {...props} />;
    case "voice":
      return <VoiceTab {...props} />;
    case "storage":
      return <StorageTab {...props} appInfo={appInfo} onRefreshModels={onRefreshModels} />;
    case "server":
      return <ServerTab {...props} saved={saved} sessions={sessions} currentId={currentId} />;
    case "usage":
      return <UsageTab {...props} onOpenSettings={onOpenSettings} />;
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
      return <TasksTab {...props} apiModels={apiModels} onOpenSettings={onOpenSettings} />;
    case "permissions":
      return <PermissionsTab {...props} />;
    case "general":
      return <GeneralTab {...props} appInfo={appInfo} />;
  }
}
