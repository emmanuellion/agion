import { useEffect, useRef } from "react";
import { ArrowUp, ListChecks, ShieldCheck, Square } from "lucide-react";
import type {
  ApiProbe,
  ApprovalMode,
  Config,
  ReasoningEffort,
  SettingsTab,
} from "../../lib/types";
import { activeModelName, activeProfile, cn, modelDisplayName } from "../../lib/format";
import { Menu, type MenuItem } from "../ui/Menu";

const EFFORTS: Array<MenuItem<ReasoningEffort>> = [
  { id: "none", label: "Aucune", description: "Réponse directe, la plus rapide." },
  { id: "low", label: "Légère", description: "Un court temps de réflexion." },
  { id: "medium", label: "Moyenne", description: "Adaptée aux tâches qui enchaînent des outils." },
  { id: "high", label: "Poussée", description: "Pour les problèmes difficiles. Plus lent." },
];

const APPROVALS: Array<MenuItem<ApprovalMode> & { short: string }> = [
  {
    id: "auto_safe",
    short: "Valider les modifications",
    label: "Valider les modifications",
    description: "Lectures et recherches libres. Écritures, suppressions et commandes attendent ton accord.",
  },
  {
    id: "always_ask",
    short: "Tout valider",
    label: "Tout valider",
    description: "Chaque appel d'outil attend ton accord, même une lecture.",
  },
  {
    id: "auto_all",
    short: "Sans validation",
    label: "Sans validation",
    description: "L'agent agit seul. À réserver à un dossier que tu peux perdre.",
  },
];

export interface ModelChoice {
  profile: string;
  model: string;
  contextWindow?: number;
}

/** Longest list shown for one service. Aggregators publish hundreds of models. */
const MAX_MODELS_PER_PROFILE = 30;

interface Props {
  value: string;
  onChange: (value: string) => void;
  onSend: () => void;
  onStop: () => void;
  running: boolean;
  /** Why sending is impossible right now, shown as the placeholder. */
  blocked: string | null;
  config: Config;
  onAgentChange: (patch: Partial<Config["agent"]>) => void;
  /** Models offered by each API profile, keyed by profile id. */
  apiModels: Record<string, ApiProbe>;
  /** Null selects the local model. */
  onModelChange: (choice: ModelChoice | null) => void;
  onOpenSettings: (tab: SettingsTab) => void;
}

export function Composer({
  value,
  onChange,
  onSend,
  onStop,
  running,
  blocked,
  config,
  apiModels,
  onAgentChange,
  onModelChange,
  onOpenSettings,
}: Props) {
  const input = useRef<HTMLTextAreaElement>(null);
  const agent = config.agent;
  const canSend = !blocked && !running && value.trim().length > 0;

  useEffect(() => {
    const el = input.current;
    if (!el) return;
    el.style.height = "0px";
    el.style.height = `${Math.min(el.scrollHeight, 240)}px`;
  }, [value]);

  useEffect(() => {
    if (!running) input.current?.focus();
  }, [running, blocked]);

  // One entry per model the account can use. The model set in the profile
  // is always listed, even when the service could not be reached.
  const choices: ModelChoice[] = config.model.profiles.flatMap((profile) => {
    const probe = apiModels[profile.id];
    const names = new Set([
      ...(profile.model ? [profile.model] : []),
      ...(probe?.models.slice(0, MAX_MODELS_PER_PROFILE) ?? []),
    ]);
    return [...names].map((model) => ({
      profile: profile.id,
      model,
      contextWindow: probe?.context_windows[model],
    }));
  });
  const models: Array<MenuItem<string>> = [
    {
      id: "local",
      label: config.model_path ? modelDisplayName(config.model_path) : "Aucun modèle local",
      description: "Sur cet ordinateur, avec llama.cpp",
    },
    ...choices.map((choice, index) => ({
      id: String(index),
      label: choice.model,
      description: config.model.profiles.find((profile) => profile.id === choice.profile)?.name,
    })),
  ];
  const current = choices.findIndex(
    (choice) =>
      choice.profile === config.model.active_profile &&
      choice.model === activeProfile(config)?.model,
  );
  const selection = config.model.provider === "api" && current >= 0 ? String(current) : "local";
  const approval = APPROVALS.find((item) => item.id === agent.approval_mode) ?? APPROVALS[0];
  const effort = EFFORTS.find((item) => item.id === agent.reasoning_effort) ?? EFFORTS[2];

  return (
    <div className="composer">
      <div className={cn("composer__box", blocked && "is-blocked")}>
        <textarea
          ref={input}
          value={value}
          rows={1}
          placeholder={blocked ?? "Décris ce que l'agent doit faire"}
          aria-label="Message"
          onChange={(event) => onChange(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
              event.preventDefault();
              if (canSend) onSend();
            }
          }}
        />
        <div className="composer__bar">
          <Menu
            label="Modèle"
            value={selection}
            items={models}
            onSelect={(id) => onModelChange(id === "local" ? null : choices[Number(id)])}
            disabled={running}
            footer={(close) => (
              <button
                type="button"
                className="link"
                onClick={() => {
                  close();
                  onOpenSettings("models");
                }}
              >
                Connecter une API ou gérer les modèles
              </button>
            )}
          >
            <span className="composer__model">{activeModelName(config)}</span>
          </Menu>
          <Menu
            label="Réflexion"
            value={agent.reasoning_effort}
            items={EFFORTS}
            onSelect={(reasoning_effort) => onAgentChange({ reasoning_effort })}
          >
            Réflexion {effort.label.toLowerCase()}
          </Menu>
          <Menu
            label="Validation des actions"
            value={agent.approval_mode}
            items={APPROVALS}
            onSelect={(approval_mode) => onAgentChange({ approval_mode })}
            tone={agent.approval_mode === "auto_all" ? "warning" : "default"}
          >
            <ShieldCheck size={13} aria-hidden />
            {approval.short}
          </Menu>
          <button
            type="button"
            className={cn("menu__trigger", agent.plan_mode && "is-on")}
            aria-pressed={agent.plan_mode}
            onClick={() => onAgentChange({ plan_mode: !agent.plan_mode })}
            title="Mode plan : l'agent lit et propose, sans rien modifier"
          >
            <ListChecks size={13} aria-hidden />
            Plan
          </button>

          <span className="composer__spacer" />
          {running ? (
            <button type="button" className="composer__send is-stop" onClick={onStop}>
              <Square size={11} fill="currentColor" aria-hidden />
              Arrêter
            </button>
          ) : (
            <button
              type="button"
              className="composer__send"
              onClick={onSend}
              disabled={!canSend}
              title="Envoyer (Entrée). Maj+Entrée pour une nouvelle ligne."
              aria-label="Envoyer"
            >
              <ArrowUp size={16} aria-hidden />
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
