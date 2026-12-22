import { useEffect, useRef, useState } from "react";
import {
  Blocks,
  BookOpen,
  Bot,
  Brain,
  CalendarClock,
  Cpu,
  Globe,
  Search,
  Settings2,
  ShieldCheck,
  Wrench,
  X,
  type LucideIcon,
} from "lucide-react";
import type { AppInfo, Config, ModelCandidate, SettingsTab } from "../../lib/types";
import { cn } from "../../lib/format";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { Dialog } from "../ui/Dialog";
import { AgentTab } from "./AgentTab";
import { GeneralTab } from "./GeneralTab";
import { ModelsTab } from "./ModelsTab";
import { MemoryTab } from "./MemoryTab";
import { PermissionsTab } from "./PermissionsTab";
import { PluginsTab } from "./PluginsTab";
import { SkillsTab } from "./SkillsTab";
import { TasksTab } from "./TasksTab";
import { ToolsTab } from "./ToolsTab";
import { WebTab } from "./WebTab";
import { Toggle, type TabProps } from "./fields";
import { searchSettings, type SettingEntry } from "./searchIndex";
import { useSettingsDraft } from "./useSettingsDraft";

/** Grouped as in the nav: the app, how the agent behaves, what it may use. */
const GROUPS: Array<Array<[SettingsTab, string, LucideIcon]>> = [
  [
    ["general", "Général", Settings2],
    ["models", "Modèles", Cpu],
  ],
  [
    ["agent", "Agent", Bot],
    ["skills", "Compétences", BookOpen],
    ["plugins", "Plugins", Blocks],
    ["memory", "Mémoire", Brain],
    ["tasks", "Tâches planifiées", CalendarClock],
  ],
  [
    ["tools", "Outils", Wrench],
    ["web", "Web", Globe],
    ["permissions", "Autorisations", ShieldCheck],
  ],
];
const TABS = GROUPS.flat();

interface Props {
  config: Config;
  initialTab: SettingsTab;
  models: ModelCandidate[];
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
  appInfo,
  onClose,
  onSave,
  onRefreshModels,
  onOpenServer,
  onRestartServer,
}: Props) {
  const settings = useSettingsDraft(config, onSave, onRestartServer);
  const { draft, setDraft, dirty, saving, error, restart, restarting } = settings;
  const [tab, setTab] = useState(initialTab);
  const expert = draft.ui.expert_mode;
  const props = { draft, update: setDraft, expert };
  const [confirmClose, setConfirmClose] = useState(false);
  const [query, setQuery] = useState("");
  const results = searchSettings(query);
  /** The setting just picked in the search, to show once its tab is on screen. */
  const [sought, setSought] = useState<SettingEntry | null>(null);
  const content = useRef<HTMLDivElement>(null);
  /** The setting whose connection was opened to reach it: one try, never a loop. */
  const opened = useRef<SettingEntry | null>(null);
  const [lookAgain, setLookAgain] = useState(0);

  const requestClose = () => (dirty ? setConfirmClose(true) : onClose());

  const openSetting = (entry: SettingEntry) => {
    setTab(entry.tab);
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
      const connection = content.current?.querySelector<HTMLElement>(
        `[data-connection="${sought.connection}"]`,
      );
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
                    {TABS.find(([id]) => id === entry.tab)?.[1]}
                    {entry.expert && ", avancé"}
                  </span>
                </button>
              ))}
            </div>
          ) : (
            GROUPS.map((group) => (
              <div className="settings__group" key={group[0][0]}>
                {group.map(([id, label, Icon]) => (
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
          <div className="settings__content" key={tab} ref={content}>
            <h2 className="settings__title">{TABS.find(([id]) => id === tab)?.[1]}</h2>
            <TabContent
              tab={tab}
              props={props}
              models={models}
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
                {restart && "Redémarre le serveur local pour appliquer ces réglages."}
              </span>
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
  appInfo,
  onRefreshModels,
  onOpenServer,
}: {
  tab: SettingsTab;
  props: TabProps;
  models: ModelCandidate[];
  appInfo: AppInfo | null;
  onRefreshModels: () => Promise<void>;
  onOpenServer: () => void;
}) {
  switch (tab) {
    case "models":
      return (
        <ModelsTab
          {...props}
          models={models}
          onRefreshModels={onRefreshModels}
          onOpenServer={onOpenServer}
        />
      );
    case "agent":
      return <AgentTab {...props} />;
    case "tools":
      return <ToolsTab {...props} />;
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
