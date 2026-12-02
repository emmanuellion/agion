import { useState } from "react";
import { X } from "lucide-react";
import type { AppInfo, Config, ModelCandidate, SettingsTab } from "../../lib/types";
import { errorMessage } from "../../lib/api";
import { cn } from "../../lib/format";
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
  onSave: (config: Config) => Promise<void>;
  onRefreshModels: () => Promise<void>;
  onOpenServer: () => void;
}

/** Edits a copy of the configuration. Nothing changes until "Enregistrer". */
export function SettingsDialog({
  config,
  initialTab,
  models,
  appInfo,
  onClose,
  onSave,
  onRefreshModels,
  onOpenServer,
}: Props) {
  const [draft, setDraft] = useState<Config>(() => structuredClone(config));
  const [tab, setTab] = useState(initialTab);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const expert = draft.ui.expert_mode;
  const dirty = JSON.stringify(draft) !== JSON.stringify(config);
  const props = { draft, update: setDraft, expert };

  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      await onSave(draft);
      onClose();
    } catch (cause) {
      setError(errorMessage(cause));
      setSaving(false);
    }
  };

  return (
    <Dialog label="Réglages" onClose={onClose} className="settings">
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
          onClick={onClose}
          aria-label="Fermer les réglages"
        >
          <X size={16} aria-hidden />
        </button>
        <div className="settings__content" key={tab}>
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
          <span className="form-error">{error}</span>
          <button type="button" className="button" onClick={onClose}>
            {dirty ? "Annuler" : "Fermer"}
          </button>
          <button
            type="button"
            className="button button--primary"
            onClick={() => void save()}
            disabled={saving || !dirty}
          >
            {saving ? "Enregistrement" : "Enregistrer"}
          </button>
        </footer>
      </div>
    </Dialog>
  );
}
