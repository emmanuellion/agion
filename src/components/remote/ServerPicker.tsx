import { useEffect, useState } from "react";
import { FileBox, Folder, FolderUp } from "lucide-react";
import { errorMessage } from "../../lib/api";
import { listFolder } from "../../lib/remote";
import { Dialog } from "../ui/Dialog";

type Listed = Awaited<ReturnType<typeof listFolder>>;

const inside = (folder: string, name: string) => `${folder.replace(/\/$/, "")}/${name}`;

/** Chooses a folder of the server, or a file in one: the dialog of a browser only sees this computer. */
export function ServerPicker({
  kind,
  extensions,
  onAnswer,
}: {
  kind: "folder" | "file";
  extensions: string[];
  onAnswer: (path: string | null) => void;
}) {
  const [wanted, setWanted] = useState<string | null>(null);
  const [typed, setTyped] = useState("");
  const [listed, setListed] = useState<Listed | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    listFolder(wanted, extensions).then(
      (found) => {
        if (!current) return;
        setListed(found);
        setTyped(found.path);
        setError(null);
      },
      (cause) => current && setError(errorMessage(cause)),
    );
    return () => {
      current = false;
    };
  }, [wanted, extensions]);

  const title =
    kind === "folder" ? "Choisir un dossier du serveur" : "Choisir un fichier du serveur";
  const empty = listed && listed.folders.length + listed.files.length === 0;

  return (
    <Dialog label={title} onClose={() => onAnswer(null)} className="remote-dialog">
      <h2>{title}</h2>
      <form
        className="field-row"
        onSubmit={(event) => {
          event.preventDefault();
          setWanted(typed);
        }}
      >
        <input
          aria-label="Chemin sur le serveur"
          value={typed}
          spellCheck={false}
          autoFocus
          onChange={(event) => setTyped(event.target.value)}
        />
        <button type="submit" className="button">
          Aller
        </button>
      </form>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <ul className="server-picker__list">
        {listed?.parent && (
          <li>
            <button type="button" onClick={() => setWanted(listed.parent)}>
              <FolderUp size={15} aria-hidden />
              Dossier parent
            </button>
          </li>
        )}
        {listed?.folders.map((name) => (
          <li key={`${name}/`}>
            <button type="button" onClick={() => setWanted(inside(listed.path, name))}>
              <Folder size={15} aria-hidden />
              {name}
            </button>
          </li>
        ))}
        {listed?.files.map((name) => (
          <li key={name}>
            <button type="button" onClick={() => onAnswer(inside(listed.path, name))}>
              <FileBox size={15} aria-hidden />
              {name}
            </button>
          </li>
        ))}
      </ul>
      {empty && <p className="hint">Rien à ouvrir dans ce dossier.</p>}
      <div className="dialog__actions">
        <button type="button" className="button" onClick={() => onAnswer(null)}>
          Annuler
        </button>
        {kind === "folder" && (
          <button
            type="button"
            className="button button--primary"
            disabled={!listed}
            onClick={() => onAnswer(listed!.path)}
          >
            Choisir ce dossier
          </button>
        )}
      </div>
    </Dialog>
  );
}
