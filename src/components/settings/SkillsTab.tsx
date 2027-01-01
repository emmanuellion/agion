import { Fragment, useEffect, useState } from "react";
import { ChevronRight } from "lucide-react";
import type { Skill, SkillSource } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { plain } from "../../lib/format";
import { told } from "../../lib/i18n";
import { Field, Section, Toggle, patchAgent, type TabProps } from "./fields";

export function SkillsTab({ draft, update }: TabProps) {
  const [skills, setSkills] = useState<Skill[]>([]);
  const [editing, setEditing] = useState<Skill | null>(null);
  const [query, setQuery] = useState("");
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

  /** Already saved as switched on: the copy being edited must not undo it. */
  const switchedOn = (id: string) =>
    update((config) =>
      config.agent.enabled_skills.includes(id)
        ? config
        : {
            ...config,
            agent: { ...config.agent, enabled_skills: [...config.agent.enabled_skills, id] },
          },
    );

  const importAll = async (found: SkillSource["skills"]) => {
    setImporting(true);
    const failed: Record<string, string> = {};
    // One refused does not stop the others.
    for (const skill of found) {
      try {
        switchedOn((await api.importSkill(skill.path)).id);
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
      const { id } = await api.saveSkill(editing);
      if (!editing.id) switchedOn(id);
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

  const toImport = (sources ?? [])
    .flatMap((source) => source.skills)
    .filter((skill) => !skill.imported).length;
  const listed = skills.filter(
    (skill) =>
      skill.id === editing?.id ||
      plain(`${told(skill.name)} ${told(skill.description)}`).includes(plain(query.trim())),
  );
  const isNew = editing && !skills.some((skill) => skill.id === editing.id);
  const editor = editing && (
    <div className="editor">
      <Field label="Nom">
        <input
          value={editing.name}
          onChange={(event) => setEditing({ ...editing, name: event.target.value })}
        />
      </Field>
      <Field label="Quand l'utiliser" wide>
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
      {error && <p className="form-error">{error}</p>}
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
  );

  return (
    <>
      <details className="section section--fold">
        <summary>
          <ChevronRight size={15} aria-hidden />
          <h3>Importer des skills</h3>
          {toImport > 0 && <span className="folds__count">{toImport} à importer</span>}
        </summary>
        <p className="section__desc">
          Ceux de tes comptes Claude Code, plugins compris, et des autres agents de l'ordinateur.
          Agion en fait une copie avec leurs fichiers, activée tout de suite : tu peux la désactiver
          dans la liste. L'original ne change pas.
        </p>
        <div className="section__body">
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
        </div>
      </details>

      <Section
        title="Activer des skills"
        description="Un skill est une instruction ajoutée au prompt du model : une méthode, un ton, des vérifications. Celui que tu crées est activé tout de suite. Tape / et son nom dans une conversation pour l'appeler."
      >
        {isNew ? (
          editor
        ) : (
          <button
            type="button"
            className="button"
            onClick={() =>
              setEditing({
                // Made from its name when it is saved.
                id: "",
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
        {error && !editing && <p className="form-error">{error}</p>}
        {skills.length > 8 && (
          <input
            type="search"
            value={query}
            placeholder="Rechercher un skill"
            aria-label="Rechercher un skill"
            onChange={(event) => setQuery(event.target.value)}
          />
        )}
        {skills.length > 0 && listed.length === 0 && <p className="hint">Aucun résultat.</p>}
        {listed.map((skill) =>
          // Edited where it stands, not under the whole list.
          editing?.id === skill.id ? (
            <Fragment key={skill.id}>{editor}</Fragment>
          ) : (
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
          ),
        )}
      </Section>
    </>
  );
}
