import { useEffect, useMemo, useState } from "react";
import {
  ChevronDown,
  FilePlus2,
  FileText,
  FolderOpen,
  FolderPlus,
  Globe,
  ListTree,
  MoveRight,
  Pencil,
  Check,
  Search,
  ScanSearch,
  Terminal,
  Trash2,
  Undo2,
  Wrench,
  X,
} from "lucide-react";
import type { Message } from "../types";
import { api } from "../api";
import { cn, prettyJson, riskLabel, riskTone, truncate } from "../helpers";

const TOOL_META: Record<string, { label: string; icon: typeof FileText }> = {
  list_dir: { label: "Dossier exploré", icon: FolderOpen },
  read_file: { label: "Fichier lu", icon: FileText },
  write_file: { label: "Fichier écrit", icon: FilePlus2 },
  edit_file: { label: "Fichier modifié", icon: Pencil },
  delete_path: { label: "Élément supprimé", icon: Trash2 },
  move_path: { label: "Élément déplacé", icon: MoveRight },
  make_dir: { label: "Dossier créé", icon: FolderPlus },
  find_files: { label: "Fichiers trouvés", icon: ListTree },
  search_text: { label: "Résultats locaux", icon: Search },
  web_search: { label: "Résultats web", icon: Globe },
  fetch_url: { label: "Page lue", icon: Globe },
  run_command: { label: "Commande exécutée", icon: Terminal },
  run_python: { label: "Script Python exécuté", icon: Terminal },
  python_setup: { label: "Environnement Python prêt", icon: Wrench },
  inspect_artifact: { label: "Livrable inspecté", icon: ScanSearch },
  remember: { label: "Mémoire enregistrée", icon: Wrench },
  recall: { label: "Mémoire consultée", icon: Search },
  forget: { label: "Mémoire supprimée", icon: Trash2 },
  undo_last: { label: "Modification annulée", icon: Undo2 },
  git: { label: "Dépôt Git inspecté", icon: FileText },
  run_tests: { label: "Tests exécutés", icon: Terminal },
  apply_patch: { label: "Patch appliqué", icon: FileText },
  project_search: { label: "Projet indexé", icon: Search },
  browse: { label: "Page ouverte", icon: Globe },
  diagnostics: { label: "Diagnostics exécutés", icon: Terminal },
  office_create: { label: "Fichier Office créé", icon: FilePlus2 },
  lsp_diagnostics: { label: "Diagnostics LSP", icon: FileText },
};

type PreviewItem = { path: string; label?: string };
type CheckItem = { label: string; ok: boolean; detail?: string };

function artifactData(output: unknown): {
  previews: PreviewItem[];
  checks: CheckItem[];
  path: string | null;
} {
  if (output && typeof output === "object" && "result" in output) {
    const result = (output as { result: unknown }).result;
    if (result && typeof result === "object") {
      const value = result as Record<string, unknown>;
      const previews = Array.isArray(value.previews)
        ? value.previews
            .filter(
              (item): item is { path: string; label?: string } =>
                Boolean(item) &&
                typeof item === "object" &&
                typeof (item as { path?: unknown }).path === "string",
            )
            .map((item) => ({ path: item.path, label: item.label }))
        : [];
      const checks = Array.isArray(value.checks)
        ? value.checks
            .filter(
              (item): item is { label: string; ok: boolean; detail?: string } =>
                Boolean(item) &&
                typeof item === "object" &&
                typeof (item as { label?: unknown }).label === "string" &&
                typeof (item as { ok?: unknown }).ok === "boolean",
            )
            .map((item) => ({ label: item.label, ok: item.ok, detail: item.detail }))
        : [];
      return {
        previews,
        checks,
        path: typeof value.path === "string" ? value.path : null,
      };
    }
  }
  return { previews: [], checks: [], path: null };
}

function parseMaybeJson(value: unknown): unknown {
  if (typeof value !== "string") return value;
  try {
    return JSON.parse(value);
  } catch {
    return value;
  }
}

export function ToolCard({
  message,
  onOpenPath,
}: {
  message: Message;
  onOpenPath?: (path: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const meta = message.meta ?? {};
  const definition = (meta.tool && TOOL_META[meta.tool]) || {
    label: meta.tool ?? message.name ?? "Outil",
    icon: Wrench,
  };
  const Icon = definition.icon;
  const failed = Boolean(meta.is_error);
  const args = parseMaybeJson(meta.args ?? {});
  const output = parseMaybeJson(message.content ?? "");
  const summary = meta.summary ?? definition.label;
  const artifact = useMemo(() => artifactData(output), [message.content]);

  return (
    <div className={cn("tool-card", failed && "tool-card--error")}>
      <button
        type="button"
        className="tool-card__head"
        onClick={() => setOpen((value) => !value)}
        aria-expanded={open}
      >
        <span className="tool-card__icon">
          <Icon size={15} />
        </span>
        <span className="tool-card__main">
          <span className="tool-card__name">
            {definition.label}
            {meta.risk && (
              <span className={cn("badge", `badge--${riskTone(meta.risk)}`)}>
                {riskLabel(meta.risk)}
              </span>
            )}
          </span>
          <span className="tool-card__summary">{summary}</span>
        </span>
        <span className={cn("tool-card__status", failed ? "is-error" : "is-ok")}>
          {failed ? "Échec" : "OK"}
        </span>
        {typeof meta.duration_ms === "number" && meta.duration_ms > 0 && (
          <span className="tool-card__duration">
            {meta.duration_ms < 1000
              ? `${meta.duration_ms} ms`
              : `${(meta.duration_ms / 1000).toFixed(1)} s`}
          </span>
        )}
        <ChevronDown size={15} className={cn("tool-card__chevron", open && "is-open")} />
      </button>

      <div className="tool-card__preview">
        <code>{truncate(failed ? extractError(output) : resultPreview(output, summary), 160)}</code>
      </div>

      <ArtifactResult
        previews={artifact.previews}
        checks={artifact.checks}
        artifactPath={artifact.path}
        onOpenPath={onOpenPath}
      />

      {open && (
        <div className="tool-card__body">
          <div className="tool-card__section">
            <div className="tool-card__label">Arguments</div>
            <pre>{prettyJson(args)}</pre>
          </div>
          <div className="tool-card__section">
            <div className="tool-card__label">Résultat</div>
            <pre>{prettyJson(output)}</pre>
          </div>
        </div>
      )}
    </div>
  );
}

function resultPreview(output: unknown, fallback: string): string {
  if (output && typeof output === "object" && "result" in output) {
    const result = (output as { result: unknown }).result;
    if (result && typeof result === "object") {
      const value = result as Record<string, unknown>;
      if (Array.isArray(value.entries)) {
        return `${value.entries.length} élément${value.entries.length === 1 ? "" : "s"}`;
      }
      if (Array.isArray(value.matches)) {
        return `${value.matches.length} résultat${value.matches.length === 1 ? "" : "s"}`;
      }
      if (Array.isArray(value.results)) {
        return `${value.results.length} résultat${value.results.length === 1 ? "" : "s"} web`;
      }
      if (typeof value.content === "string" && value.content.trim()) {
        return value.content.trim().split("\n")[0];
      }
      if (typeof value.stdout === "string" && value.stdout.trim()) {
        return value.stdout.trim().split("\n")[0];
      }
      if (typeof value.versions === "string") {
        return value.versions;
      }
      if (Array.isArray(value.installed)) {
        return `${value.installed.length} paquet${value.installed.length === 1 ? "" : "s"} installé${value.installed.length === 1 ? "" : "s"}`;
      }
      if (Array.isArray(value.checks)) {
        const ok = value.checks.filter(
          (item) => Boolean(item) && typeof item === "object" && (item as { ok?: unknown }).ok,
        ).length;
        const previews = Array.isArray(value.previews) ? value.previews.length : 0;
        return `${ok}/${value.checks.length} contrôle${value.checks.length === 1 ? "" : "s"} · ${previews} aperçu${previews === 1 ? "" : "s"}`;
      }
      if (typeof value.bytes === "number") {
        return `${value.bytes} octet${value.bytes === 1 ? "" : "s"}`;
      }
      if (typeof value.path === "string") {
        return value.path;
      }
    }
  }
  return fallback;
}

function extractError(output: unknown): string {
  if (output && typeof output === "object" && "error" in output) {
    return String((output as { error: unknown }).error);
  }
  return typeof output === "string" ? output : "Erreur inconnue";
}


function ArtifactResult({
  previews,
  checks,
  artifactPath,
  onOpenPath,
}: {
  previews: PreviewItem[];
  checks: CheckItem[];
  artifactPath: string | null;
  onOpenPath?: (path: string) => void;
}) {
  const [images, setImages] = useState<Record<string, string>>({});
  const [errors, setErrors] = useState<Record<string, string>>({});
  const signature = previews.map((item) => item.path).join("|");

  useEffect(() => {
    let cancelled = false;
    setImages({});
    setErrors({});
    for (const item of previews) {
      void api
        .readPreview(item.path)
        .then((data) => {
          if (!cancelled) {
            setImages((previous) => ({ ...previous, [item.path]: data }));
          }
        })
        .catch((cause) => {
          if (!cancelled) {
            setErrors((previous) => ({ ...previous, [item.path]: String(cause) }));
          }
        });
    }
    return () => {
      cancelled = true;
    };
  }, [signature, previews]);

  if (previews.length === 0 && checks.length === 0) return null;

  return (
    <div className="artifact-result">
      {artifactPath && onOpenPath && (
        <div className="artifact-open">
          <button
            type="button"
            className="artifact-preview__open"
            onClick={() => onOpenPath(artifactPath)}
          >
            Ouvrir le fichier
          </button>
        </div>
      )}

      {checks.length > 0 && (
        <div className="artifact-checks">
          {checks.map((check, index) => (
            <div
              className={cn("artifact-check", check.ok ? "is-ok" : "is-error")}
              key={`${check.label}-${index}`}
            >
              <span className="artifact-check__icon">
                {check.ok ? <Check size={13} /> : <X size={13} />}
              </span>
              <span className="artifact-check__label">{check.label}</span>
              {check.detail && <span className="artifact-check__detail">{check.detail}</span>}
            </div>
          ))}
        </div>
      )}

      {previews.length > 0 && (
        <div className="artifact-previews">
          {previews.map((item) => (
            <figure className="artifact-preview" key={item.path}>
              {images[item.path] ? (
                <button
                  type="button"
                  className="artifact-preview__image"
                  onClick={() => onOpenPath?.(item.path)}
                  title="Ouvrir l'aperçu"
                >
                  <img src={images[item.path]} alt={item.label ?? "Aperçu du livrable"} />
                </button>
              ) : (
                <div className="artifact-preview__loading">
                  {errors[item.path] ? "Aperçu indisponible" : "Chargement de l'aperçu…"}
                </div>
              )}
              <figcaption>
                <span>{item.label ?? "Aperçu"}</span>
                {onOpenPath && (
                  <button
                    type="button"
                    className="artifact-preview__open"
                    onClick={() => onOpenPath(item.path)}
                  >
                    Ouvrir l'aperçu
                  </button>
                )}
              </figcaption>
            </figure>
          ))}
        </div>
      )}
    </div>
  );
}
