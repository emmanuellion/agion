import { useEffect, useRef } from "react";
import { ArrowUp, Folder, ListChecks, ShieldCheck, Square } from "lucide-react";
import type { ApiProbe, ApprovalMode, Config, ReasoningEffort, SettingsTab } from "../../lib/types";
import {
  activeModelName,
  activeProfile,
  cn,
  formatNumber,
  modelDisplayName,
  plural,
} from "../../lib/format";
import { Menu, type MenuItem } from "../ui/Menu";

const EFFORTS: Array<MenuItem<ReasoningEffort>> = [
  {
    id: "none",
    label: "Aucune",
    description: "Réponse directe, la plus rapide.",
  },
  { id: "low", label: "Légère", description: "Un court temps de réflexion." },
  {
    id: "medium",
    label: "Moyenne",
    description: "Adaptée aux tâches qui enchaînent des outils.",
  },
  {
    id: "high",
    label: "Poussée",
    description: "Pour les problèmes difficiles. Plus lent.",
  },
];

const APPROVALS: Array<MenuItem<ApprovalMode> & { short: string }> = [
  {
    id: "auto_safe",
    short: "Valider les modifications",
    label: "Valider les modifications",
    description:
      "Lectures et recherches libres. Écritures, suppressions et commandes attendent ton accord.",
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

const approvalOf = (mode: ApprovalMode) =>
  APPROVALS.find((item) => item.id === mode) ?? APPROVALS[0];
const effortOf = (effort: ReasoningEffort) =>
  EFFORTS.find((item) => item.id === effort) ?? EFFORTS[2];

export interface ModelChoice {
  profile: string;
  model: string;
  contextWindow?: number;
}

/** Figures of the conversation shown under the input. */
export interface ConversationStats {
  turns: number;
  steps: number;
  /** Totals of the conversation. Every request resends the prompt, so input adds up fast. */
  input: number;
  output: number;
  cached: number;
  /** Speeds of the last run, in tokens per second. Prefill excludes the cache. */
  speed: {
    prefill: number | null;
    decode: number | null;
    estimated: boolean;
  } | null;
  /** Prompt size of the last request against the context budget. */
  context: { tokens: number; budget: number } | null;
}

const compact = new Intl.NumberFormat("fr-FR", {
  notation: "compact",
  maximumFractionDigits: 1,
});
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
  stats: ConversationStats | null;
  /** Folder the agent works in for this conversation. */
  workspace: string;
  /** Folders offered in the menu, the settings' default first. */
  workspaces: string[];
  onWorkspaceChange: (path: string) => void;
  onPickWorkspace: () => void;
  /** Conversation generating elsewhere. One run at a time: sending waits for it. */
  elsewhere: { id: string; title: string } | null;
  onOpenSession: (id: string) => void;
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
  stats,
  workspace,
  workspaces,
  onWorkspaceChange,
  onPickWorkspace,
  elsewhere,
  onOpenSession,
}: Props) {
  const input = useRef<HTMLTextAreaElement>(null);
  const agent = config.agent;
  const canSend = !blocked && !running && !elsewhere && value.trim().length > 0;

  useEffect(() => {
    const el = input.current;
    if (!el) return;
    el.style.height = "0px";
    el.style.height = `${Math.min(el.scrollHeight, 240)}px`;
  }, [value]);

  useEffect(() => {
    if (running) return;
    // Never steal the focus from another field or from an open dialog.
    const active = document.activeElement;
    if (active && active !== document.body) return;
    if (document.querySelector('[role="dialog"]')) return;
    input.current?.focus();
  }, [running, blocked]);

  const { choices, models, selection } = modelMenu(config, apiModels);
  const approval = approvalOf(agent.approval_mode);
  const effort = effortOf(agent.reasoning_effort);

  return (
    <div className="composer">
      {elsewhere && (
        <p className="composer__elsewhere" role="status">
          Une réponse est en cours dans « {elsewhere.title} ».
          <button type="button" className="link" onClick={() => onOpenSession(elsewhere.id)}>
            Voir la conversation
          </button>
        </p>
      )}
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
          <div className="composer__options">
            <Menu
              label="Dossier de travail"
              value={workspace}
              items={workspaces.map((path, index) => ({
                id: path,
                label: index === 0 ? "Espace de travail" : folderName(path),
                badge: index === 0 ? "Par défaut" : undefined,
                description: path,
              }))}
              onSelect={onWorkspaceChange}
              disabled={running}
              footer={(close) => (
                <button
                  type="button"
                  className="link"
                  onClick={() => {
                    close();
                    onPickWorkspace();
                  }}
                >
                  Choisir un autre dossier
                </button>
              )}
            >
              <Folder size={13} aria-hidden />
              <span className="composer__folder">
                {workspace === workspaces[0] ? "Espace de travail" : folderName(workspace)}
              </span>
            </Menu>
            <Menu
              label="Réflexion"
              value={agent.reasoning_effort}
              items={EFFORTS}
              onSelect={(reasoning_effort) => onAgentChange({ reasoning_effort })}
              disabled={running}
            >
              Réflexion {effort.label.toLowerCase()}
            </Menu>
            <Menu
              label="Validation des actions"
              value={agent.approval_mode}
              items={APPROVALS}
              onSelect={(approval_mode) => onAgentChange({ approval_mode })}
              tone={agent.approval_mode === "auto_all" ? "warning" : "default"}
              disabled={running}
            >
              <ShieldCheck size={13} aria-hidden />
              {approval.short}
            </Menu>
            <button
              type="button"
              className={cn("menu__trigger", agent.plan_mode && "is-on")}
              aria-pressed={agent.plan_mode}
              onClick={() => onAgentChange({ plan_mode: !agent.plan_mode })}
              disabled={running}
              title="Mode plan : l'agent lit et propose, sans rien modifier"
            >
              <ListChecks size={13} aria-hidden />
              Plan
            </button>
          </div>
          <div className="composer__right">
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
      {stats && <StatsLine stats={stats} />}
    </div>
  );
}

/** Entries of the model menu, and the one in use. */
function modelMenu(config: Config, apiModels: Record<string, ApiProbe>) {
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
  return { choices, models, selection };
}

function folderName(path: string) {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

function StatsLine({ stats }: { stats: ConversationStats }) {
  type Figure = { text: string; title?: string };
  // Three chunks: activity, speeds of the last run, tokens of the conversation.
  const activity: Figure[] = [
    { text: `${plural(stats.turns, "tour")}, ${plural(stats.steps, "étape")}` },
  ];
  const speeds: Figure[] = [];
  const speed = stats.speed;
  if (speed?.prefill != null) {
    speeds.push({
      text: `Lecture ${speed.estimated ? "~" : ""}${compact.format(Math.round(speed.prefill))} t/s`,
      title: speed.estimated
        ? "Prefill en tokens par seconde, estimé : prompt hors cache divisé par l'attente du premier token, réseau compris."
        : "Prefill en tokens par seconde, mesuré par le serveur, cache exclu.",
    });
  }
  if (speed?.decode != null) {
    speeds.push({
      text: `Écriture ${compact.format(Math.round(speed.decode))} t/s`,
      title: "Decode en tokens par seconde, dernière réponse.",
    });
  }
  const tokens: Figure[] =
    stats.input > 0
      ? [
          {
            text: `Entrée ${compact.format(stats.input)}`,
            title:
              "Tokens envoyés au modèle sur toute la conversation. Chaque étape renvoie le prompt.",
          },
          { text: `Sortie ${compact.format(stats.output)}`, title: "Tokens écrits par le modèle." },
          {
            text: `Cache ${Math.round((stats.cached / stats.input) * 100)} %`,
            title: `${formatNumber(stats.cached)} tokens d'entrée lus depuis le cache.`,
          },
        ]
      : [];
  const groups = [activity, speeds, tokens].filter((group) => group.length > 0);
  const context = stats.context;
  const used = context ? Math.min(1, context.tokens / context.budget) : 0;
  return (
    <div className="composer__stats">
      <span className="composer__figures">
        {groups.map((group) => (
          <span key={group[0].text} className="composer__group">
            {group.map((figure) => (
              <span key={figure.text} title={figure.title}>
                {figure.text}
              </span>
            ))}
          </span>
        ))}
      </span>
      {context && (
        <span
          className={cn("ring", used > 0.72 && "is-high")}
          title={`Contexte : ${formatNumber(context.tokens)} tokens sur ${formatNumber(context.budget)}. Au-delà de 72 %, les anciens échanges sont résumés.`}
        >
          <svg viewBox="0 0 16 16" aria-hidden>
            <circle cx="8" cy="8" r="6" pathLength="100" />
            <circle cx="8" cy="8" r="6" pathLength="100" strokeDasharray={`${used * 100} 100`} />
          </svg>
          Contexte {Math.round(used * 100)} %
        </span>
      )}
    </div>
  );
}
