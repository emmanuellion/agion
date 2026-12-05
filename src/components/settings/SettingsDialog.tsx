import { useEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import type { AppInfo, Config, ModelCandidate, SettingsTab } from "../../lib/types";
import { errorMessage } from "../../lib/api";
import { cn } from "../../lib/format";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { Dialog } from "../ui/Dialog";
import { AgentTab } from "./AgentTab";
import { GeneralTab } from "./GeneralTab";
import { ModelsTab } from "./ModelsTab";
import { SkillsTab } from "./SkillsTab";
import { ToolsTab } from "./ToolsTab";
import { WebTab } from "./WebTab";
import { Toggle } from "./fields";

const TABS: Array<[SettingsTab, string]> = [
  ["models", "Modèles"],
  ["agent", "Agent"],
  ["tools", "Outils"],
  ["web", "Web"],
  ["skills", "Compétences"],
  ["general", "Général"],
];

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
  const [draft, setDraft] = useState<Config>(() => structuredClone(config));
  const [tab, setTab] = useState(initialTab);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const expert = draft.ui.expert_mode;
  const dirty = JSON.stringify(draft) !== JSON.stringify(config);
  const props = { draft, update: setDraft, expert };
  const [restart, setRestart] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [savedTick, setSavedTick] = useState(0);
  const [confirmClose, setConfirmClose] = useState(false);

  // "Enregistré" stays two seconds, or until the next edit.
  useEffect(() => {
    if (savedTick === 0) return;
    const timer = window.setTimeout(() => setSavedTick(0), 2000);
    return () => window.clearTimeout(timer);
  }, [savedTick]);

  const save = async () => {
    if (saving || !dirty) return;
    const sent = JSON.stringify(draft);
    setSaving(true);
    setError(null);
    try {
      const result = await onSave(draft);
      // Take the stored values only if nothing was typed while saving.
      setDraft((current) =>
        JSON.stringify(current) === sent ? structuredClone(result.config) : current,
      );
      setRestart((value) => value || result.restart);
      setSavedTick((value) => value + 1);
    } catch (cause) {
      setError(errorMessage(cause));
    }
    setSaving(false);
  };

  const restartServer = async () => {
    setRestarting(true);
    setError(null);
    try {
      await onRestartServer();
      setRestart(false);
    } catch (cause) {
      setError(errorMessage(cause));
    }
    setRestarting(false);
  };

  const requestClose = () => (dirty ? setConfirmClose(true) : onClose());

  const saveRef = useRef(save);
  saveRef.current = save;
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
        event.preventDefault();
        void saveRef.current();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <>
      <Dialog label="Réglages" onClose={requestClose} className="settings">
        <nav className="settings__nav" aria-label="Sections des réglages">
          <h2>Réglages</h2>
          {TABS.map(([id, label]) => (
            <button
              type="button"
              key={id}
              className={cn("settings__tab", tab === id && "is-current")}
              aria-current={tab === id}
              onClick={() => setTab(id)}
            >
              {label}
            </button>
          ))}
          <div className="settings__expert">
            <Toggle
              checked={expert}
              onChange={(expert_mode) =>
                setDraft((value) => ({ ...value, ui: { ...value.ui, expert_mode } }))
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
          <div className="settings__content" key={tab}>
            <h2 className="settings__title">{TABS.find(([id]) => id === tab)?.[1]}</h2>
            {tab === "models" && (
              <ModelsTab
                {...props}
                models={models}
                onRefreshModels={onRefreshModels}
                onOpenServer={onOpenServer}
              />
            )}
            {tab === "agent" && <AgentTab {...props} />}
            {tab === "tools" && <ToolsTab {...props} />}
            {tab === "web" && <WebTab {...props} />}
            {tab === "skills" && <SkillsTab {...props} />}
            {tab === "general" && <GeneralTab {...props} appInfo={appInfo} />}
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
                onClick={() => void restartServer()}
                disabled={restarting}
              >
                {restarting ? "Redémarrage" : "Redémarrer le serveur"}
              </button>
            )}
            <span className="settings__saved" role="status">
              {savedTick > 0 && !dirty && "Enregistré"}
            </span>
            <button type="button" className="button" onClick={requestClose}>
              {dirty ? "Annuler" : "Fermer"}
            </button>
            <button
              type="button"
              className="button button--primary"
              onClick={() => void save()}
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
