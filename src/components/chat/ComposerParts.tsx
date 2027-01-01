import { useState, type ReactNode } from "react";
import {
  ArrowUp,
  FileText,
  Flame,
  Folder,
  FoldVertical,
  GitBranch,
  Hexagon,
  Image as ImageIcon,
  Pencil,
  ShieldCheck,
  Square,
  X,
} from "lucide-react";
import type {
  ApiProbe,
  ApprovalMode,
  Attachment,
  Config,
  ModelCandidate,
  ReasoningEffort,
  SettingsTab,
} from "../../lib/types";
import {
  activeModelName,
  activeProfile,
  cn,
  formatBytes,
  formatNumber,
  plural,
} from "../../lib/format";
import { EFFORTS } from "../../lib/efforts";
import {
  programOf,
  LOCAL,
  choiceLabel,
  modelGroups,
  modelsTab,
  type ModelChoice,
} from "../../lib/models";
import { recentModels } from "../../lib/recentModels";
import { api } from "../../lib/api";
import { formatTokens } from "../../lib/usage";
import { useEvery } from "../../hooks/useEvery";
import { Menu, type MenuItem } from "../ui/Menu";
import { FileLook } from "./FileLook";
import { showPicture } from "./Lightbox";
import { ImageThumb } from "./Media";

const APPROVALS: Array<MenuItem<ApprovalMode> & { short: string }> = [
  {
    id: "auto_safe",
    short: "Valider les modifs",
    label: "Valider les modifications",
    description:
      "Lectures, recherches et tests dans le sandbox partent seuls. Le reste attend ton accord.",
  },
  {
    id: "always_ask",
    short: "Tout valider",
    label: "Tout valider",
    description: "Chaque tool call attend ton accord, même une lecture.",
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

/** What stands above the box: a setup problem, the messages that wait, a run elsewhere. */
export function ComposerNotes({
  notice,
  queued,
  onWithdraw,
  elsewhere,
  goal,
  onShowComparison,
  onClearGoal,
  onOpenSession,
}: {
  notice: { text: string; action: string; run: () => void } | null;
  /** Messages the agent has not read yet. */
  queued: Array<{ id: string; text: string }>;
  /** Takes one back, to write it again or for good. */
  onWithdraw?: (id: string, edit: boolean) => void;
  elsewhere: { id: string; title: string } | null;
  /** What the conversation aims at, set with `/goal`. */
  goal?: string | null;
  onClearGoal?: () => void;
  onShowComparison?: () => void;
  onOpenSession: (id: string) => void;
}) {
  return (
    <>
      {onShowComparison && (
        <p className="composer__elsewhere">
          D'autres models ont reçu la même demande.
          <button type="button" className="link" onClick={onShowComparison}>
            Voir la comparaison
          </button>
        </p>
      )}
      {goal && (
        <p className="composer__goal" role="status">
          <span className="composer__goal-label">Objectif</span>
          <span className="composer__goal-text">{goal}</span>
          {onClearGoal && (
            <button type="button" className="link" onClick={onClearGoal}>
              Effacer
            </button>
          )}
        </p>
      )}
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
          {queued.map(({ id, text }) => (
            <li key={id}>
              <span className="composer__queued-state">En attente</span>
              <span className="composer__queued-text" title={text}>
                {text}
              </span>
              {onWithdraw && (
                <>
                  <button
                    type="button"
                    className="ghost"
                    onClick={() => onWithdraw(id, true)}
                    title="Reprendre ce message pour le modifier"
                    aria-label="Modifier"
                  >
                    <Pencil size={13} aria-hidden />
                  </button>
                  <button
                    type="button"
                    className="ghost"
                    onClick={() => onWithdraw(id, false)}
                    title="Retirer ce message"
                    aria-label="Retirer"
                  >
                    <X size={13} aria-hidden />
                  </button>
                </>
              )}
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
  sessionId,
  onRemove,
  onOpenPath,
}: {
  files: Attachment[];
  /** Conversation whose folder the files belong to, to read their picture. */
  sessionId?: string | null;
  onRemove: (path: string) => void;
  /** Opens a file with its own application. */
  onOpenPath: (path: string) => void;
}) {
  /** The file shown in large. A picture has its own way. */
  const [look, setLook] = useState<Attachment | null>(null);
  if (files.length === 0) return null;
  return (
    <ul className="attachments" aria-label="Pièces jointes">
      {files.map((file) => (
        <li key={file.path} className="attachment">
          <button
            type="button"
            className="attachment__look"
            onClick={() =>
              file.image
                ? showPicture({ path: file.path, sessionId: sessionId ?? null, name: file.name })
                : setLook(file)
            }
            aria-label={`Voir ${file.name} en grand`}
            title={file.path}
          >
            {file.image ? (
              <ImageThumb
                path={file.path}
                sessionId={sessionId ?? null}
                className="attachment__thumb"
                fallback={<ImageIcon size={14} aria-hidden />}
              />
            ) : (
              <FileText size={14} aria-hidden />
            )}
            <span className="attachment__name">{file.name}</span>
            <span className="attachment__size">{formatBytes(file.size)}</span>
          </button>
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
      {look && (
        <FileLook
          path={look.path}
          name={look.name}
          sessionId={sessionId ?? null}
          onOpen={() => onOpenPath(look.path)}
          onClose={() => setLook(null)}
        />
      )}
    </ul>
  );
}

/** For a scheduled task: a first entry that keeps what the settings say, whatever it becomes. */
interface Follow {
  /** The settings hold now: the button shows what they say. */
  on: boolean;
  onPick: () => void;
}

const FOLLOW = "follow";
const FOLLOW_ITEM = { id: FOLLOW, label: "Comme mes réglages" } as const;

const FollowMark = () => <span className="menu__detail">comme mes réglages</span>;

/** How much the model thinks. */
export function EffortMenu({
  agent,
  efforts,
  onChange,
  disabled,
}: {
  agent: Config["agent"];
  /** Levels the model in use takes. */
  efforts: ReasoningEffort[];
  onChange: (patch: Partial<Config["agent"]>) => void;
  /** A run keeps the settings it started with. */
  disabled: boolean;
}) {
  if (efforts.length === 0) return null;
  return (
    <Menu
      label="Effort"
      value={agent.reasoning_effort}
      items={EFFORTS.filter((item) => efforts.includes(item.id))}
      onSelect={(reasoning_effort) => onChange({ reasoning_effort })}
      disabled={disabled}
    >
      {EFFORTS.find((item) => item.id === agent.reasoning_effort)?.label}
    </Menu>
  );
}

/** Keeps the conversation in the cache of its service during the pauses. */
export function KeepWarm({
  every,
  on,
  onChange,
}: {
  /** Minutes between two readings. Null: this model does not need it, or cannot. */
  every: number | null;
  on: boolean;
  onChange: (on: boolean) => void;
}) {
  if (every === null) return null;
  const how =
    every < 10
      ? "Garder le cache : pendant tes pauses, Agion fait relire la conversation toutes les 4 minutes environ, au prix du cache. Utile pour une pause de moins d'une heure : au-delà, ces relectures coûtent plus que de tout relire une fois. Arrêt 4 heures après ton dernier message, ou si Agion est fermé ou l'ordinateur en veille."
      : "Garder le cache : pendant tes pauses, Agion fait relire la conversation toutes les 55 minutes environ, au prix du cache, pour que ton prochain message ne la relise pas au prix fort. Chaque relecture compte dans ton quota. Arrêt 4 heures après ton dernier message, ou si Agion est fermé ou l'ordinateur en veille.";
  return (
    <button
      type="button"
      className={cn("menu__trigger status__warm", on && "is-on")}
      aria-pressed={on}
      aria-label="Garder le cache"
      title={how}
      onClick={() => onChange(!on)}
    >
      <Flame size={13} aria-hidden />
    </button>
  );
}

/** What the agent may do without asking. */
export function ApprovalMenu({
  agent,
  onChange,
  disabled,
  follow,
}: {
  agent: Config["agent"];
  onChange: (patch: Partial<Config["agent"]>) => void;
  /** A run keeps the settings it started with. */
  disabled: boolean;
  follow?: Follow;
}) {
  return (
    <Menu<ApprovalMode | typeof FOLLOW>
      label="Validation des actions"
      value={follow?.on ? FOLLOW : agent.approval_mode}
      items={follow ? [FOLLOW_ITEM, ...APPROVALS] : APPROVALS}
      onSelect={(id) => (id === FOLLOW ? follow?.onPick() : onChange({ approval_mode: id }))}
      tone={agent.approval_mode === "auto_all" ? "warning" : "default"}
      disabled={disabled}
    >
      <ShieldCheck size={13} aria-hidden />
      {approvalOf(agent.approval_mode).short}
      {follow?.on && <FollowMark />}
    </Menu>
  );
}

/** The model in use, and the ones the connections offer. */
export function ModelMenu({
  config,
  apiModels,
  localModels,
  onModelChange,
  onOpenSettings,
  disabled,
  follow,
}: {
  config: Config;
  apiModels: Record<string, ApiProbe>;
  localModels: ModelCandidate[];
  onModelChange: (choice: ModelChoice) => void;
  onOpenSettings: (tab: SettingsTab) => void;
  disabled: boolean;
  follow?: Follow;
}) {
  // The last models are read again each time the menu opens.
  const [, setOpened] = useState(0);
  const menu = modelMenu(config, apiModels, localModels);
  const { choices, selection } = menu;
  // Following the settings, no model of the list is the one picked.
  const items = withRecent(follow?.on ? { ...menu, selection: FOLLOW } : menu);
  // Two accounts may have the same models: the name tells which one answers.
  const accounts = config.model.profiles.filter((item) => programOf(item.base_url));
  const account =
    config.model.provider === "api" && accounts.length > 1
      ? accounts.find((item) => item.id === config.model.active_profile)
      : undefined;
  return (
    <Menu
      label="Model"
      value={follow?.on ? FOLLOW : selection}
      items={follow ? [FOLLOW_ITEM, ...items] : items}
      onSelect={(id) => (id === FOLLOW ? follow?.onPick() : onModelChange(choices.get(id)!))}
      onOpen={() => setOpened((count) => count + 1)}
      disabled={disabled}
      empty="Aucun model pour l'instant."
      search="Rechercher un model"
      footer={(close) => (
        <button
          type="button"
          className="link"
          onClick={() => {
            close();
            onOpenSettings(modelsTab(config));
          }}
        >
          Connecter une API ou gérer les models
        </button>
      )}
    >
      <Hexagon size={13} aria-hidden />
      <span className="composer__model">
        {[activeModelName(config), choices.get(selection)?.origin ?? account?.name]
          .filter(Boolean)
          .join(", ")}
      </span>
      {follow?.on && <FollowMark />}
    </Menu>
  );
}

/** Summarises the conversation, then goes on with the model picked, on any connection. */
export function CompactMenu({
  config,
  apiModels,
  localModels,
  onCompact,
  disabled,
}: {
  config: Config;
  apiModels: Record<string, ApiProbe>;
  localModels: ModelCandidate[];
  onCompact: (choice: ModelChoice) => void;
  disabled: boolean;
}) {
  const { choices, items, selection } = modelMenu(config, apiModels, localModels);
  return (
    <Menu
      label="Compact vers"
      items={items.map((item) => (item.id === selection ? { ...item, badge: "Actuel" } : item))}
      onSelect={(id) => onCompact(choices.get(id)!)}
      disabled={disabled}
      empty="Aucun model pour l'instant."
      search="Rechercher un model"
      footer={() =>
        config.agent.compact_without_model
          ? "Agion raccourcit la conversation sans model, puis le model choisi la continue sans la relire en entier. Les messages affichés restent."
          : "Le model choisi résume la conversation, puis la continue sans la relire en entier. Les messages affichés restent."
      }
    >
      <FoldVertical size={13} aria-label="Compact" />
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
        <button
          type="button"
          className="composer__send is-stop"
          onClick={onStop}
          title="Arrêter l'agent (Échap)"
        >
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

/** Entries of the model menus: the same list in both, by connection. */
function modelMenu(
  config: Config,
  apiModels: Record<string, ApiProbe>,
  localModels: ModelCandidate[],
) {
  const id = (choice: { profile: string; model: string }) => `${choice.profile} ${choice.model}`;
  const choices = new Map<string, ModelChoice>();
  const items: Array<MenuItem<string>> = [];
  for (const group of modelGroups(config, apiModels, localModels)) {
    for (const choice of group.models) {
      choices.set(id(choice), choice);
      items.push({ id: id(choice), label: choiceLabel(choice), group: group.name });
    }
  }
  const selection =
    config.model.provider === "api"
      ? id({ profile: config.model.active_profile, model: activeProfile(config)?.model ?? "" })
      : id({ profile: LOCAL, model: config.model_path ?? "" });
  return { choices, items, selection };
}

/** A long list starts with the last models picked: the same ones in every conversation. */
function withRecent({ choices, items, selection }: ReturnType<typeof modelMenu>) {
  if (items.length <= 8) return items;
  const recent = recentModels().flatMap((choice) => {
    const id = `${choice.profile} ${choice.model}`;
    const item = items.find((other) => other.id === id);
    if (!item) return [];
    const known = choices.get(id)!;
    choices.set(`recent ${id}`, known);
    // Away from its connection's heading, a name that two of them have says which.
    return [
      {
        ...item,
        id: `recent ${id}`,
        detail: known.origin,
        group: "Récents",
        current: id === selection,
      },
    ];
  });
  return [...recent, ...items];
}

/** How full the model's context is; past 85 % the oldest exchanges get summarised. */
function ContextUse({ context }: { context: { tokens: number; budget: number } }) {
  const used = Math.min(1, context.tokens / context.budget);
  const label = `Context : ${formatNumber(context.tokens)} tokens sur ${formatNumber(context.budget)}. À partir de 85 % environ, les anciens échanges sont résumés.`;
  return (
    <span
      className={cn("status__text", used > 0.85 && "is-high")}
      title={label}
      aria-label={label}
      role="img"
    >
      {Math.round(used * 100)} % / {formatTokens(context.budget)}
    </span>
  );
}

/** The state of the conversation, set in the top border of the box. */
export function StatusLine({
  model,
  sessionId,
  workspace,
  revision,
  context,
  compact,
  title,
}: {
  /** Menus of the model and of its effort. */
  model: ReactNode;
  sessionId: string | null;
  /** Null for a free talk, which has no folder. */
  workspace: string | null;
  /** The branch is read again when it changes. */
  revision: unknown;
  context: { tokens: number; budget: number } | null;
  /** Menu that summarises the conversation. */
  compact: ReactNode;
  /** Null while the conversation has none of its own. */
  title: string | null;
}) {
  const [git, setGit] = useState<{ branch: string; changed: number | null } | null>(null);
  useEvery(
    async (current) => {
      const next = sessionId && workspace ? await api.gitState(sessionId).catch(() => null) : null;
      if (current()) setGit(next);
    },
    5000,
    [sessionId, workspace, revision],
  );
  return (
    <div className="status">
      <div className="status__part status__model">{model}</div>
      {workspace && (
        <div className="status__part status__folder" title={workspace}>
          <Folder size={13} aria-hidden />
          <span className="status__name">
            {workspace.split(/[\\/]/).filter(Boolean).pop() ?? workspace}
          </span>
        </div>
      )}
      {workspace && git && (
        <div
          className="status__part status__branch"
          title={
            git.changed
              ? `Branche ${git.branch}, ${plural(git.changed, "fichier")} à commiter`
              : `Branche ${git.branch}`
          }
        >
          <GitBranch size={13} aria-hidden />
          <span className="status__name">{git.branch}</span>
          {Boolean(git.changed) && <span className="status__changed">+{git.changed}</span>}
        </div>
      )}
      {(context || compact) && (
        <div className="status__part status__context">
          {context && <ContextUse context={context} />}
          {compact}
        </div>
      )}
      {title && (
        <div className="status__title">
          <span title={title}>{title}</span>
        </div>
      )}
    </div>
  );
}
