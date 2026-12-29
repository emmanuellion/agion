import { useEffect, useState } from "react";
import type { Skill, SkillSource } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { told } from "../../lib/i18n";
import { Field, Section, Toggle, patchAgent, type TabProps } from "./fields";

export function SkillsTab({ draft, update }: TabProps) {
  const [skills, setSkills] = useState<Skill[]>([]);
  const [editing, setEditing] = useState<Skill | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [sources, setSources] = useState<SkillSource[] | null>(null);
  const [importing, setImporting] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  /** Why each skill was refused, by path. */
  const [refused, setRefused] = useState<Record<string, string>>({});
  const enabled = draft.agent.enabled_skills;

  const reload = () =>
    api
      .listSkills()
      .then(setSkills)
      .catch((cause) => setError(errorMessage(cause)));
  const search = () =>
    api
      .listOtherSkills()
      .then(setSources)
      .catch((cause) => setSearchError(errorMessage(cause)));
  useEffect(() => {
    void reload();
    void search();
  }, []);

  const importAll = async (found: SkillSource["skills"]) => {
    setImporting(true);
    const failed: Record<string, string> = {};
    // One refused does not stop the others.
    for (const skill of found) {
      try {
        const { id } = await api.importSkill(skill.path);
        // Already saved as switched on: the copy being edited must not undo it.
        update((config) =>
          config.agent.enabled_skills.includes(id)
            ? config
            : {
                ...config,
                agent: { ...config.agent, enabled_skills: [...config.agent.enabled_skills, id] },
              },
        );
      } catch (cause) {
        failed[skill.path] = errorMessage(cause);
      }
    }
    await Promise.all([reload(), search()]);
    setRefused(failed);
    setImporting(false);
  };

  const setEnabled = (ids: string[]) => patchAgent(update, { enabled_skills: ids });
  const save = async () => {
    if (!editing) return;
    setError(null);
    try {
      await api.saveSkill(editing);
      setEditing(null);
      await reload();
    } catch (cause) {
      setError(errorMessage(cause));
    }
  };
  const remove = async (skill: Skill) => {
    setError(null);
    try {
      await api.deleteSkill(skill.id);
      setEnabled(enabled.filter((id) => id !== skill.id));
      setEditing(null);
      await Promise.all([reload(), search()]);
    } catch (cause) {
      setError(errorMessage(cause));
    }
  };

  return (
    <>
      <Section
        title="Activer des skills"
        description="Un skill est une instruction ajoutée au prompt du model : une méthode, un ton, des vérifications. Active seulement ceux qui servent à la tâche du moment."
      >
        {skills.map((skill) => (
          <div className="skill" key={skill.id}>
            <Toggle
              checked={enabled.includes(skill.id)}
              onChange={(on) =>
                setEnabled(on ? [...enabled, skill.id] : enabled.filter((id) => id !== skill.id))
              }
              label={told(skill.name)}
              description={told(skill.description)}
            />
            <button type="button" className="link" onClick={() => setEditing({ ...skill })}>
              {skill.builtin ? "Personnaliser" : "Modifier"}
            </button>
          </div>
        ))}

        {editing ? (
          <div className="editor">
            <div className="grid">
              <Field label="Nom">
                <input
                  value={editing.name}
                  onChange={(event) => setEditing({ ...editing, name: event.target.value })}
                />
              </Field>
              <Field label="Quand l'utiliser">
                <input
                  value={editing.description}
                  onChange={(event) => setEditing({ ...editing, description: event.target.value })}
                />
              </Field>
              <Field label="Instruction" hint="Ajoutée telle quelle au prompt du model." wide>
                <textarea
                  rows={7}
                  value={editing.instructions}
                  onChange={(event) => setEditing({ ...editing, instructions: event.target.value })}
                />
              </Field>
            </div>
            <div className="row">
              <button
                type="button"
                className="button button--primary"
                onClick={() => void save()}
                disabled={!editing.name.trim()}
              >
                Enregistrer le skill
              </button>
              <button type="button" className="button" onClick={() => setEditing(null)}>
                Annuler
              </button>
              <span className="row__spacer" />
              {!editing.builtin && skills.some((skill) => skill.id === editing.id) && (
                <button
                  type="button"
                  className="button button--quiet-danger"
                  onClick={() => void remove(editing)}
                >
                  Supprimer
                </button>
              )}
            </div>
          </div>
        ) : (
          <button
            type="button"
            className="button"
            onClick={() =>
              setEditing({
                id: `skill-${Date.now().toString(36)}`,
                name: "",
                description: "",
                instructions: "",
                builtin: false,
              })
            }
          >
            Créer un skill
          </button>
        )}
        {error && <p className="form-error">{error}</p>}
      </Section>

      <Section
        title="Importer des skills"
        description="Ceux de tes comptes Claude Code, plugins compris, et des autres agents de l'ordinateur. Agion en fait une copie avec leurs fichiers, activée tout de suite : tu peux la désactiver dans la liste au-dessus. L'original ne change pas."
      >
        {sources?.length === 0 && (
          <p className="hint">Aucun skill trouvé chez les autres agents de l'ordinateur.</p>
        )}
        {sources?.map((source) => {
          const left = source.skills.filter((skill) => !skill.imported);
          const failed = left.filter((skill) => refused[skill.path]).length;
          return (
            <details className="skill-source" key={source.folder}>
              <summary>
                {source.name} <span className="skill-source__folder">{source.folder}</span>
                <span className="skill-source__count">
                  {left.length === 0 ? "Tout est importé" : `${left.length} à importer`}
                </span>
              </summary>
              {left.length > 1 && (
                <button
                  type="button"
                  className="button"
                  disabled={importing}
                  onClick={() => void importAll(left)}
                >
                  {importing ? "Import…" : `Importer les ${left.length} skills`}
                </button>
              )}
              {failed > 0 && (
                <p className="form-error" role="alert">
                  {failed === 1 ? "Un skill refusé" : `${failed} skills refusés`}, raison indiquée
                  dans la liste.
                </p>
              )}
              <ul>
                {source.skills.map((skill) => (
                  <li key={skill.path}>
                    <span className="toggle__text">
                      <span className="toggle__label">{skill.name}</span>
                      <span className="hint skill-source__about" title={skill.description}>
                        {skill.description}
                      </span>
                      {refused[skill.path] && (
                        <span className="form-error">{refused[skill.path]}</span>
                      )}
                    </span>
                    {skill.imported ? (
                      <span className="hint">Importé</span>
                    ) : (
                      <button
                        type="button"
                        className="button"
                        aria-label={`Importer ${skill.name}`}
                        disabled={importing}
                        onClick={() => void importAll([skill])}
                      >
                        Importer
                      </button>
                    )}
                  </li>
                ))}
              </ul>
            </details>
          );
        })}
        {searchError && (
          <p className="form-error" role="alert">
            {searchError}
          </p>
        )}
      </Section>
    </>
  );
}
