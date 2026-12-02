import { useEffect, useState } from "react";
import { ChevronDown, ChevronRight, File, Folder, X } from "lucide-react";
import { api, errorMessage } from "../api";
import type { WorkspaceTreeEntry } from "../types";
import { cn } from "../helpers";

function Row({
  entry,
  depth,
  onOpenPath,
}: {
  entry: WorkspaceTreeEntry;
  depth: number;
  onOpenPath: (path: string) => void;
}) {
  const [open, setOpen] = useState(depth < 1);
  const hasChildren = entry.children.length > 0;
  return (
    <div>
      <button
        type="button"
        className="file-tree__row"
        style={{ paddingLeft: `${8 + depth * 14}px` }}
        onClick={() => (entry.is_dir ? setOpen((value) => !value) : onOpenPath(entry.path))}
        title={entry.path}
      >
        {entry.is_dir ? (
          hasChildren ? (
            open ? <ChevronDown size={12} /> : <ChevronRight size={12} />
          ) : (
            <span className="file-tree__spacer" />
          )
        ) : (
          <span className="file-tree__spacer" />
        )}
        {entry.is_dir ? <Folder size={13} /> : <File size={13} />}
        <span>{entry.name}</span>
      </button>
      {entry.is_dir && open && entry.children.map((child) => (
        <Row key={child.path} entry={child} depth={depth + 1} onOpenPath={onOpenPath} />
      ))}
    </div>
  );
}

export function FileTree({
  onClose,
  onOpenPath,
}: {
  onClose: () => void;
  onOpenPath: (path: string) => void;
}) {
  const [entries, setEntries] = useState<WorkspaceTreeEntry[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let cancelled = false;
    void api
      .workspaceTree(undefined, 2)
      .then((tree) => {
        if (!cancelled) setEntries(tree);
      })
      .catch((cause) => {
        if (!cancelled) setError(errorMessage(cause));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  return (
    <aside className="file-tree" aria-label="Explorateur de fichiers">
      <div className="file-tree__head">
        <span>Espace de travail</span>
        <button type="button" className="icon-button small" onClick={onClose} title="Fermer">
          <X size={15} />
        </button>
      </div>
      <div className={cn("file-tree__body", loading && "is-loading")}>
        {loading && <div className="file-tree__empty">Chargement…</div>}
        {error && <div className="file-tree__error">{error}</div>}
        {!loading && !error && entries.length === 0 && (
          <div className="file-tree__empty">Dossier vide.</div>
        )}
        {entries.map((entry) => (
          <Row key={entry.path} entry={entry} depth={0} onOpenPath={onOpenPath} />
        ))}
      </div>
      <div className="file-tree__foot">Clic sur un fichier pour l’ouvrir.</div>
    </aside>
  );
}
