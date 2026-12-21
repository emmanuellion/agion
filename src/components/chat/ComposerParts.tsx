import {
  ArrowUp,
  FileText,
  Image as ImageIcon,
  ListChecks,
  ShieldCheck,
  Square,
  X,
} from "lucide-react";
import type {
  ApiProbe,
  ApprovalMode,
  Attachment,
  Config,
  ReasoningEffort,
  SettingsTab,
} from "../../lib/types";
import {
  activeModelName,
  activeProfile,
  cn,
  formatBytes,
  formatNumber,
  modelDisplayName,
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

/** Longest list shown for one service. Aggregators publish hundreds of models. */
const MAX_MODELS_PER_PROFILE = 30;

/** What stands above the box: a setup problem, the messages that wait, a run elsewhere. */
export function ComposerNotes({
  notice,
  queued,
  elsewhere,
  onOpenSession,
}: {
  notice: { text: string; action: string; run: () => void } | null;
  queued: string[];
  elsewhere: { id: string; title: string } | null;
  onOpenSession: (id: string) => void;
}) {
  return (
    <>
      {notice && (
        <div className="notice notice--bar" role="status">
          <span>{notice.text}</span>
          <button type="button" className="button button--small" onClick={notice.run}>
            {notice.action}
          </button>
        </div>
      )}
      {queued.length > 0 && (
        <ul className="composer__queued" aria-label="Messages en attente">
          {queued.map((text, index) => (
            <li key={index} title={text}>
              <span className="composer__queued-state">En attente</span>
              <span className="composer__queued-text">{text}</span>
            </li>
          ))}
        </ul>
      )}
      {elsewhere && (
        <p className="composer__elsewhere" role="status">
          Une réponse est en cours dans « {elsewhere.title} ».
          <button type="button" className="link" onClick={() => onOpenSession(elsewhere.id)}>
            Voir la conversation
          </button>
        </p>
      )}
    </>
  );
}

/** Files joined to the next message. */
export function Attachments({
  files,
  onRemove,
}: {
  files: Attachment[];
  onRemove: (path: string) => void;
}) {
  if (files.length === 0) return null;
  return (
    <ul className="attachments" aria-label="Pièces jointes">
      {files.map((file) => (
        <li key={file.path} className="attachment" title={file.path}>
          {file.image ? <ImageIcon size={14} aria-hidden /> : <FileText size={14} aria-hidden />}
          <span className="attachment__name">{file.name}</span>
          <span className="attachment__size">{formatBytes(file.size)}</span>
          <button
            type="button"
            className="attachment__remove"
            onClick={() => onRemove(file.path)}
            aria-label={`Retirer ${file.name}`}
            title="Retirer"
          >
            <X size={12} aria-hidden />
          </button>
        </li>
      ))}
    </ul>
  );
}

/** How the agent works on the next message: reasoning, approvals, plan mode. */
export function AgentOptions({
  agent,
  onChange,
  disabled,
}: {
  agent: Config["agent"];
  onChange: (patch: Partial<Config["agent"]>) => void;
  /** A run keeps the settings it started with. */
  disabled: boolean;
}) {
  return (
    <>
      <Menu
        label="Réflexion"
        value={agent.reasoning_effort}
        items={EFFORTS}
        onSelect={(reasoning_effort) => onChange({ reasoning_effort })}
        disabled={disabled}
      >
        {effortOf(agent.reasoning_effort).label}
      </Menu>
      <Menu
        label="Validation des actions"
        value={agent.approval_mode}
        items={APPROVALS}
        onSelect={(approval_mode) => onChange({ approval_mode })}
        tone={agent.approval_mode === "auto_all" ? "warning" : "default"}
        disabled={disabled}
      >
        <ShieldCheck size={13} aria-hidden />
        {approvalOf(agent.approval_mode).short}
      </Menu>
      <button
        type="button"
        className={cn("menu__trigger", agent.plan_mode && "is-on")}
        aria-pressed={agent.plan_mode}
        onClick={() => onChange({ plan_mode: !agent.plan_mode })}
        disabled={disabled}
        title="Mode plan : l'agent lit et propose, sans rien modifier"
      >
        <ListChecks size={13} aria-hidden />
        Plan
      </button>
    </>
  );
}

/** The model in use, and the ones the connections offer. */
export function ModelMenu({
  config,
  apiModels,
  onModelChange,
  onOpenSettings,
  disabled,
}: {
  config: Config;
  apiModels: Record<string, ApiProbe>;
  onModelChange: (choice: ModelChoice | null) => void;
  onOpenSettings: (tab: SettingsTab) => void;
  disabled: boolean;
}) {
  const { choices, models, selection } = modelMenu(config, apiModels);
  return (
    <Menu
      label="Modèle"
      value={selection}
      items={models}
      onSelect={(id) => onModelChange(id === "local" ? null : choices[Number(id)])}
      disabled={disabled}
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
  );
}

/** Stop during a run, and the arrow that sends. */
export function SendButtons({
  running,
  filled,
  canSend,
  onSend,
  onStop,
}: {
  running: boolean;
  /** Something is typed or joined. */
  filled: boolean;
  canSend: boolean;
  onSend: () => void;
  onStop: () => void;
}) {
  return (
    <>
      {running && (
        <button type="button" className="composer__send is-stop" onClick={onStop}>
          <Square size={11} fill="currentColor" aria-hidden />
          Arrêter
        </button>
      )}
      {/* During a run the arrow only shows once there is something to send. */}
      {(!running || filled) && (
        <button
          type="button"
          className="composer__send"
          onClick={onSend}
          disabled={!canSend}
          title={
            running
              ? "Envoyer à l'agent sans attendre la fin (Entrée)"
              : "Envoyer (Entrée). Maj+Entrée pour une nouvelle ligne."
          }
          aria-label="Envoyer"
        >
          <ArrowUp size={16} aria-hidden />
        </button>
      )}
    </>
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
    // A removed local model leaves the list as soon as an API can answer.
    ...(config.model_path || choices.length === 0
      ? [
          {
            id: "local",
            label: config.model_path ? modelDisplayName(config.model_path) : "Aucun modèle local",
            description: "Sur cet ordinateur, avec llama.cpp",
          },
        ]
      : []),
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

/** How full the model's context is; past 85 % the oldest exchanges get summarised. */
export function ContextRing({ context }: { context: { tokens: number; budget: number } }) {
  const used = Math.min(1, context.tokens / context.budget);
  const label = `Contexte : ${formatNumber(context.tokens)} tokens sur ${formatNumber(context.budget)}. À partir de 85 % environ, les anciens échanges sont résumés.`;
  return (
    <span
      className={cn("ring", used > 0.85 && "is-high")}
      title={label}
      aria-label={label}
      role="img"
    >
      <svg viewBox="0 0 16 16" aria-hidden>
        <circle cx="8" cy="8" r="6" pathLength="100" />
        <circle cx="8" cy="8" r="6" pathLength="100" strokeDasharray={`${used * 100} 100`} />
      </svg>
      {Math.round(used * 100)} %
    </span>
  );
}
