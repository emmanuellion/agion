import { memo, useContext, useEffect, useMemo, useState } from "react";
import {
  Check,
  ChevronRight,
  FileSearch,
  Globe,
  ListTree,
  Pencil,
  Terminal,
  Trash2,
  X,
} from "lucide-react";
import type { Message, MessageMeta, Risk } from "../../lib/types";
import { MediaSession } from "./Media";
import { showPicture } from "./Lightbox";
import { pictureFile } from "./PictureMenu";
import { api } from "../../lib/api";
import { cn, formatDuration, plural, prettyJson } from "../../lib/format";
import { told as inWords } from "../../lib/i18n";

const RISK_ICONS: Record<Risk, typeof Globe> = {
  read: FileSearch,
  network: Globe,
  write: Pencil,
  destructive: Trash2,
  shell: Terminal,
};

interface Preview {
  path: string;
  label?: string;
}

interface CheckResult {
  label: string;
  ok: boolean;
  detail?: string;
}

function parseJson(value: unknown): unknown {
  if (typeof value !== "string") return value;
  try {
    return JSON.parse(value);
  } catch {
    return value;
  }
}

function resultOf(output: unknown): Record<string, unknown> | null {
  if (!output || typeof output !== "object") return null;
  const result = (output as { result?: unknown }).result;
  return result && typeof result === "object" ? (result as Record<string, unknown>) : null;
}

/** Short count shown next to the summary, when the result has one. */
function outcome(result: Record<string, unknown> | null): string | null {
  if (!result) return null;
  if (Array.isArray(result.entries)) return plural(result.entries.length, "élément");
  if (Array.isArray(result.matches)) return plural(result.matches.length, "résultat");
  if (Array.isArray(result.results)) return plural(result.results.length, "résultat");
  if (Array.isArray(result.checks)) {
    const passed = result.checks.filter((check) => (check as CheckResult)?.ok).length;
    return `${passed} sur ${plural(result.checks.length, "contrôle")}`;
  }
  if (typeof result.total_lines === "number") return plural(result.total_lines, "ligne");
  if (typeof result.exit_code === "number" && result.exit_code !== 0) {
    return `code ${result.exit_code}`;
  }
  return null;
}

function errorOf(output: unknown): string {
  if (output && typeof output === "object" && "error" in output) {
    return inWords(String((output as { error: unknown }).error));
  }
  return typeof output === "string" ? inWords(output) : "Erreur inconnue";
}

/**
 * A call worth seeing in a folded group: it failed, or it shows checks or previews.
 * Those are `told` once by the card that ends the work.
 */
function isNotable(message: Message, told: boolean): boolean {
  if (message.meta?.is_error) return true;
  if (told) return false;
  const result = resultOf(parseJson(message.content ?? ""));
  return Array.isArray(result?.previews) || Array.isArray(result?.checks);
}

/** Shortest group folded once done: one or two calls read faster than their summary. */
const FOLD_FROM = 3;

/**
 * The calls of one step. While the agent works they all show; once done, a long group folds
 * to one line and keeps only the calls that failed or produced something to look at.
 */
export function ToolGroup({
  messages,
  live,
  told = false,
  onOpenPath,
}: {
  messages: Message[];
  live: boolean;
  /** The card under the answer shows the pictures of these calls. */
  told?: boolean;
  onOpenPath: (path: string) => void;
}) {
  const [unfolded, setUnfolded] = useState<boolean | null>(null);
  const foldable = messages.length >= FOLD_FROM;
  const open = !foldable || (unfolded ?? live);
  const notable = useMemo(
    () => messages.filter((message) => isNotable(message, told)),
    [messages, told],
  );
  const failed = messages.filter((message) => message.meta?.is_error).length;
  const duration = messages.reduce((total, message) => total + (message.meta?.duration_ms ?? 0), 0);
  const shown = open ? messages : notable;

  return (
    <div className="tools">
      {foldable && (
        <button
          type="button"
          className="tool__head tools__head"
          onClick={() => setUnfolded(!open)}
          aria-expanded={open}
        >
          <ListTree size={14} className="tool__icon" aria-hidden />
          <span className="tool__summary">{plural(messages.length, "action")}</span>
          {failed > 0 && <span className="tool__failed">{plural(failed, "échec")}</span>}
          {duration > 0 && <span className="tool__duration">{formatDuration(duration)}</span>}
          <ChevronRight size={14} className={cn("tool__chevron", open && "is-open")} aria-hidden />
        </button>
      )}
      {shown.map((message) => (
        <ToolRow key={message.id} message={message} told={told} onOpenPath={onOpenPath} />
      ))}
    </div>
  );
}

export const ToolRow = memo(function ToolRow({
  message,
  told = false,
  onOpenPath,
}: {
  message: Message;
  told?: boolean;
  onOpenPath: (path: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const meta = message.meta ?? {};
  const failed = Boolean(meta.is_error);
  const output = useMemo(() => parseJson(message.content ?? ""), [message.content]);
  const result = resultOf(output);
  const name = meta.tool ?? message.name;

  return (
    <div className={cn("tool", failed && "is-failed")}>
      <ToolHead
        meta={meta}
        summary={meta.summary ? inWords(meta.summary) : (name ?? "Tool")}
        count={failed ? null : outcome(result)}
        open={open}
        onToggle={() => setOpen((value) => !value)}
      />

      {failed && !open && <p className="tool__error">{errorOf(output)}</p>}

      {(open || !told) && <Artifact result={result} onOpenPath={onOpenPath} />}

      {open && <ToolDetail name={name} args={meta.args} output={output} />}
    </div>
  );
});

/** The line always shown: kind of action, summary, count, state and duration. */
function ToolHead({
  meta,
  summary,
  count,
  open,
  onToggle,
}: {
  meta: MessageMeta;
  summary: string;
  count: string | null;
  open: boolean;
  onToggle: () => void;
}) {
  const risk = meta.risk ?? "read";
  const Icon = RISK_ICONS[risk] ?? FileSearch;
  return (
    <button type="button" className="tool__head" onClick={onToggle} aria-expanded={open}>
      <Icon size={14} className={cn("tool__icon", `risk-${risk}`)} aria-hidden />
      <span className="tool__summary" title={summary}>
        {summary}
      </span>
      {count && <span className="tool__count">{count}</span>}
      {meta.is_error && <span className="tool__failed">Échec</span>}
      {Boolean(meta.duration_ms) && (
        <span className="tool__duration">{formatDuration(meta.duration_ms ?? 0)}</span>
      )}
      <ChevronRight size={14} className={cn("tool__chevron", open && "is-open")} aria-hidden />
    </button>
  );
}

/** Raw arguments and result, shown once the row is opened. */
function ToolDetail({
  name,
  args,
  output,
}: {
  name?: string | null;
  args: unknown;
  output: unknown;
}) {
  return (
    <div className="tool__body">
      <div className="tool__label">Arguments de {name}</div>
      <pre>{prettyJson(parseJson(args ?? {}))}</pre>
      <div className="tool__label">Résultat</div>
      <pre>{prettyJson(output)}</pre>
    </div>
  );
}

/** Checks and page previews returned by inspect_artifact and browse. */
function Artifact({
  result,
  onOpenPath,
}: {
  result: Record<string, unknown> | null;
  onOpenPath: (path: string) => void;
}) {
  const previews = useMemo<Preview[]>(
    () =>
      Array.isArray(result?.previews)
        ? (result.previews as Preview[]).filter((item) => typeof item?.path === "string")
        : [],
    [result],
  );
  const checks = Array.isArray(result?.checks)
    ? (result.checks as CheckResult[]).filter((item) => typeof item?.label === "string")
    : [];
  const sessionId = useContext(MediaSession);
  const [images, setImages] = useState<Record<string, string | null>>({});
  const signature = previews.map((item) => item.path).join("|");

  useEffect(() => {
    let cancelled = false;
    setImages({});
    for (const item of previews) {
      api
        .readPreview(item.path)
        .catch(() => null)
        .then((data) => {
          if (!cancelled) setImages((previous) => ({ ...previous, [item.path]: data }));
        });
    }
    return () => {
      cancelled = true;
    };
    // The path list is the identity of the previews.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [signature]);

  if (previews.length === 0 && checks.length === 0) return null;
  const file = typeof result?.path === "string" ? result.path : null;

  return (
    <div className="artifact">
      {checks.length > 0 && (
        <ul className="artifact__checks">
          {checks.map((check, index) => (
            <li key={`${check.label}-${index}`} className={check.ok ? "is-ok" : "is-failed"}>
              {check.ok ? <Check size={13} aria-hidden /> : <X size={13} aria-hidden />}
              <span>{inWords(check.label)}</span>
              {check.detail && <span className="artifact__detail">{inWords(check.detail)}</span>}
            </li>
          ))}
        </ul>
      )}

      {previews.length > 0 && (
        <div className="artifact__previews">
          {previews.map((item) => {
            const image = images[item.path];
            return (
              <figure key={item.path}>
                {image ? (
                  <button
                    type="button"
                    onClick={() =>
                      showPicture({
                        path: item.path,
                        sessionId,
                        name: item.label ? inWords(item.label) : "",
                        src: image,
                      })
                    }
                    title="Ouvrir l'aperçu en grand"
                  >
                    <img
                      src={image}
                      alt={item.label ? inWords(item.label) : "Aperçu du fichier"}
                      {...pictureFile(item.path, sessionId)}
                    />
                  </button>
                ) : (
                  <div className="artifact__placeholder">
                    {image === null ? "Aperçu indisponible" : "Chargement de l'aperçu"}
                  </div>
                )}
                {item.label && <figcaption>{inWords(item.label)}</figcaption>}
              </figure>
            );
          })}
        </div>
      )}

      {file && (
        <button type="button" className="link" onClick={() => onOpenPath(file)}>
          Ouvrir le fichier
        </button>
      )}
    </div>
  );
}
