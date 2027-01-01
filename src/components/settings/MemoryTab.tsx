import { useEffect, useState } from "react";
import type { MemoryEntry } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { formatBytes } from "../../lib/format";

const day = new Intl.DateTimeFormat("fr-FR", { day: "numeric", month: "short", year: "numeric" });
import { Field, Section } from "./fields";

/** The memory being edited; `isNew` until it is saved under its name. */
interface Draft {
  name: string;
  content: string;
  isNew: boolean;
}

/**
 * What the agent wrote down with remember, one note per name. Changes save at once:
 * they are files of the agent, not part of the settings draft.
 */
export function MemoryTab() {
  const [entries, setEntries] = useState<MemoryEntry[] | null>(null);
  const [editing, setEditing] = useState<Draft | null>(null);
  const [error, setError] = useState<string | null>(null);

  const reload = () =>
    api
      .listMemories()
      .then(setEntries)
      .catch((cause) => setError(errorMessage(cause)));
  useEffect(() => void reload(), []);

  const act = async (action: () => Promise<unknown>) => {
    setError(null);
    try {
      await action();
      setEditing(null);
      await reload();
    } catch (cause) {
      setError(errorMessage(cause));
    }
  };

  const open = async (name: string) => {
    setError(null);
    try {
      setEditing({ name, content: await api.readMemory(name), isNew: false });
    } catch (cause) {
      setError(errorMessage(cause));
    }
  };

  const editor = editing && (
    <div className="editor">
      {editing.isNew ? (
        <Field label="Nom" hint="Lettres, chiffres, tirets. Une note du même nom est remplacée.">
          <input
            value={editing.name}
            autoFocus
            spellCheck={false}
            placeholder="preferences-redaction"
            onChange={(event) => setEditing({ ...editing, name: event.target.value })}
          />
        </Field>
      ) : (
        <p className="memories__name">{editing.name}</p>
      )}
      <Field label="Contenu">
        <textarea
          rows={8}
          value={editing.content}
          autoFocus={!editing.isNew}
          onChange={(event) => setEditing({ ...editing, content: event.target.value })}
        />
      </Field>
      {error && <p className="form-error">{error}</p>}
      <div className="row">
        <button
          type="button"
          className="button button--primary"
          disabled={!editing.name.trim() || !editing.content.trim()}
          onClick={() => void act(() => api.saveMemory(editing.name, editing.content))}
        >
          Enregistrer la note
        </button>
        <button type="button" className="button" onClick={() => setEditing(null)}>
          Annuler
        </button>
        <span className="row__spacer" />
        {!editing.isNew && (
          <button
            type="button"
            className="button button--quiet-danger"
            onClick={() => void act(() => api.deleteMemory(editing.name))}
          >
            Oublier
          </button>
        )}
      </div>
    </div>
  );

  return (
    <Section
      title="Ce que l'agent retient"
      description="L'agent note ici ce qui servira dans d'autres conversations : tes préférences, des décisions, des conventions. Il en voit la liste à chaque conversation et lit une note quand elle le concerne."
    >
      {entries?.length === 0 && !editing && (
        <p className="hint">
          Rien pour l'instant. L'agent ajoute une note quand tu lui demandes de retenir quelque
          chose.
        </p>
      )}

      {editing?.isNew ? (
        editor
      ) : (
        <button
          type="button"
          className="button"
          onClick={() => setEditing({ name: "", content: "", isNew: true })}
        >
          Ajouter une note
        </button>
      )}
      {error && !editing && <p className="form-error">{error}</p>}

      {entries && entries.length > 0 && (
        <ul className="memories">
          {entries.map((entry) => (
            <li key={entry.name}>
              {/* Edited where it stands, not under the whole list. */}
              {editing && !editing.isNew && editing.name === entry.name ? (
                editor
              ) : (
                <button
                  type="button"
                  className="memories__item"
                  onClick={() => void open(entry.name)}
                >
                  <span className="memories__title">{entry.title || entry.name}</span>
                  <span className="memories__meta">
                    {entry.name} · {formatBytes(entry.size)} · {day.format(entry.updated_at)}
                  </span>
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
    </Section>
  );
}
