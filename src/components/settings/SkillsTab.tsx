import { useEffect, useState } from "react";
import type { Skill } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { Field, Section, Toggle, patchAgent, type TabProps } from "./fields";

export function SkillsTab({ draft, update }: TabProps) {
  const [skills, setSkills] = useState<Skill[]>([]);
  const [editing, setEditing] = useState<Skill | null>(null);
  const [error, setError] = useState<string | null>(null);
  const enabled = draft.agent.enabled_skills;

  const reload = () =>
    api
      .listSkills()
      .then(setSkills)
      .catch((cause) => setError(errorMessage(cause)));
  useEffect(() => void reload(), []);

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
      await reload();
    } catch (cause) {
      setError(errorMessage(cause));
    }
  };

  return (
    <Section
      title="Activer des compétences"
      description="Une compétence est une consigne ajoutée aux instructions du modèle : une méthode, un ton, des vérifications. Active seulement celles qui servent à la tâche du moment."
    >
      {skills.map((skill) => (
        <div className="skill" key={skill.id}>
          <Toggle
            checked={enabled.includes(skill.id)}
            onChange={(on) =>
              setEnabled(on ? [...enabled, skill.id] : enabled.filter((id) => id !== skill.id))
            }
            label={skill.name}
            description={skill.description}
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
            <Field label="Consigne" hint="Ajoutée telle quelle aux instructions du modèle." wide>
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
              Enregistrer la compétence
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
          Créer une compétence
        </button>
      )}
      {error && <p className="form-error">{error}</p>}
    </Section>
  );
}
