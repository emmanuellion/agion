import { useEffect, useRef } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  ArrowUp,
  FileText,
  Image as ImageIcon,
  ListChecks,
  Paperclip,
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
import { PromptPicker } from "./PromptPicker";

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

interface Props {
  value: string;
  onChange: (value: string) => void;
  onSend: () => void;
  onStop: () => void;
  running: boolean;
  /** Why sending is impossible right now, shown as the placeholder. */
  blocked: string | null;
  /** Setup problem with its fix, shown on top of the box it blocks. */
  notice: { text: string; action: string; run: () => void } | null;
  config: Config;
  onAgentChange: (patch: Partial<Config["agent"]>) => void;
  /** Models offered by each API profile, keyed by profile id. */
  apiModels: Record<string, ApiProbe>;
  /** Null selects the local model. */
  onModelChange: (choice: ModelChoice | null) => void;
  onOpenSettings: (tab: SettingsTab) => void;
  /** Prompt size of the last request against the context budget. */
  context: { tokens: number; budget: number } | null;
  /** Conversation generating elsewhere when no other run can start: sending waits for it. */
  elsewhere: { id: string; title: string } | null;
  /** Messages written during the run, which it has not taken yet. */
  queued?: string[];
  onOpenSession: (id: string) => void;
  /** Files joined to the next message, already copied next to the conversation. */
  attachments: Attachment[];
  /** Paths chosen in the file picker. */
  onAttachFiles: (paths: string[]) => void;
  /** Content pasted from the clipboard, in base64. */
  onAttachData: (name: string, base64: string) => void;
  onRemoveAttachment: (path: string) => void;
  /** Files are dragged over the window: the box shows where they will land. */
  dropping: boolean;
  /** A failure to show the user, outside the composer. */
  onError: (message: string) => void;
}

/** A pasted file's bytes in base64, without the data URL prefix. */
function readBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).split(",")[1] ?? "");
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
}

export function Composer({
  value,
  onChange,
  onSend,
  onStop,
  running,
  blocked,
  notice,
  config,
  apiModels,
  onAgentChange,
  onModelChange,
  onOpenSettings,
  context,
  elsewhere,
  queued = [],
  onOpenSession,
  attachments,
  onAttachFiles,
  onAttachData,
  onRemoveAttachment,
  dropping,
  onError,
}: Props) {
  const input = useRef<HTMLTextAreaElement>(null);
  const agent = config.agent;
  const filled = value.trim().length > 0 || attachments.length > 0;
  // During its own run the conversation takes messages for the next step, whatever runs elsewhere.
  const canSend = !blocked && (running || !elsewhere) && filled;

  const pick = async () => {
    const picked = await open({ multiple: true, directory: false });
    const paths = Array.isArray(picked) ? picked : picked ? [picked] : [];
    if (paths.length > 0) onAttachFiles(paths);
  };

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
      {elsewhere && !running && (
        <p className="composer__elsewhere" role="status">
          Une réponse est en cours dans « {elsewhere.title} ».
          <button type="button" className="link" onClick={() => onOpenSession(elsewhere.id)}>
            Voir la conversation
          </button>
        </p>
      )}
      <div className={cn("composer__box", blocked && "is-blocked", dropping && "is-dropping")}>
        {dropping && <div className="composer__drop">Dépose les fichiers pour les joindre</div>}
        {attachments.length > 0 && (
          <ul className="attachments" aria-label="Pièces jointes">
            {attachments.map((file) => (
              <li key={file.path} className="attachment" title={file.path}>
                {file.image ? (
                  <ImageIcon size={14} aria-hidden />
                ) : (
                  <FileText size={14} aria-hidden />
                )}
                <span className="attachment__name">{file.name}</span>
                <span className="attachment__size">{formatBytes(file.size)}</span>
                <button
                  type="button"
                  className="attachment__remove"
                  onClick={() => onRemoveAttachment(file.path)}
                  aria-label={`Retirer ${file.name}`}
                  title="Retirer"
                >
                  <X size={12} aria-hidden />
                </button>
              </li>
            ))}
          </ul>
        )}
        <textarea
          ref={input}
          value={value}
          rows={1}
          // The notice above already says why; the placeholder would only repeat it.
          placeholder={
            (!notice && blocked) ||
            (running
              ? "Écris à l'agent sans attendre : il lira ton message à sa prochaine étape"
              : "Décris ce que l'agent doit faire")
          }
          aria-label="Message"
          onChange={(event) => onChange(event.target.value)}
          onPaste={(event) => {
            // Copied text pastes as usual; a copied file or screenshot is joined instead.
            const files = Array.from(event.clipboardData.files);
            if (files.length === 0) return;
            event.preventDefault();
            for (const file of files) {
              const name = file.name || `capture-${Date.now()}.${file.type.split("/")[1] || "png"}`;
              void readBase64(file).then((data) => onAttachData(name, data));
            }
          }}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
              event.preventDefault();
              if (canSend) onSend();
            }
          }}
        />
        <div className="composer__bar">
          <div className="composer__options">
            <button
              type="button"
              className="menu__trigger composer__attach"
              onClick={() => void pick()}
              title="Joindre des fichiers. Tu peux aussi les glisser ou coller une capture."
              aria-label="Joindre des fichiers"
            >
              <Paperclip size={14} aria-hidden />
            </button>
            {config.tools.mcp_servers.some((server) => server.enabled) && (
              <PromptPicker
                onInsert={(text) => {
                  onChange(value.trim() ? `${value.trimEnd()}\n\n${text}` : text);
                  input.current?.focus();
                }}
                onError={onError}
              />
            )}
            <Menu
              label="Réflexion"
              value={agent.reasoning_effort}
              items={EFFORTS}
              onSelect={(reasoning_effort) => onAgentChange({ reasoning_effort })}
              disabled={running}
            >
              {effort.label}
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
            {context && <ContextRing context={context} />}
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
          </div>
        </div>
      </div>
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

/** How full the model's context is; past 72 % the oldest exchanges get summarised. */
function ContextRing({ context }: { context: { tokens: number; budget: number } }) {
  const used = Math.min(1, context.tokens / context.budget);
  const label = `Contexte : ${formatNumber(context.tokens)} tokens sur ${formatNumber(context.budget)}. Au-delà de 72 %, les anciens échanges sont résumés.`;
  return (
    <span
      className={cn("ring", used > 0.72 && "is-high")}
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
