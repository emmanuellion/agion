import { useEffect, useState } from "react";
import { FolderOpen } from "lucide-react";
import type { FoundPlugin, Plugin, PluginSettings } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { told } from "../../lib/i18n";
import { Field, Section, Toggle, type TabProps } from "./fields";

/** "3 skills, 1 serveur MCP" */
function contents(plugin: Plugin): string {
  const count = (n: number, one: string, many: string) => (n ? [`${n} ${n > 1 ? many : one}`] : []);
  return [
    ...count(plugin.skills.length, "skill", "skills"),
    ...count(plugin.servers.length, "serveur MCP", "serveurs MCP"),
  ].join(", ");
}

/**
 * Installing and deleting act at once, on files. Enabling a plugin and the values
 * it asks for belong to the settings: they wait for « Enregistrer ».
 */
export function PluginsTab({ draft, update }: TabProps) {
  const [plugins, setPlugins] = useState<Plugin[] | null>(null);
  const [source, setSource] = useState("");
  const [found, setFound] = useState<FoundPlugin[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const reload = () =>
    api
      .listPlugins()
      .then(setPlugins)
      .catch((cause) => setError(errorMessage(cause)));
  useEffect(() => void reload(), []);

  const settingsOf = (name: string): PluginSettings =>
    draft.plugins.find((plugin) => plugin.name === name) ?? { name, enabled: false, variables: {} };
  const patch = (name: string, change: Partial<PluginSettings>) =>
    update((config) => {
      const known = config.plugins.find((plugin) => plugin.name === name);
      const next = { ...(known ?? { name, enabled: false, variables: {} }), ...change };
      return {
        ...config,
        plugins: [...config.plugins.filter((plugin) => plugin.name !== name), next],
      };
    });

  const act = async (action: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await action();
      await reload();
    } catch (cause) {
      setError(errorMessage(cause));
    } finally {
      setBusy(false);
    }
  };
  const install = (from: string) =>
    act(async () => {
      const result = await api.installPlugin(from);
      if ("choose" in result) {
        setFound(result.choose);
        return;
      }
      setFound([]);
      setSource("");
    });
  const remove = (name: string) =>
    act(async () => {
      await api.deletePlugin(name);
      update((config) => ({
        ...config,
        plugins: config.plugins.filter((plugin) => plugin.name !== name),
      }));
    });
  const browse = async () => {
    try {
      const folder = await api.pickFolder();
      if (folder) await install(folder);
    } catch (cause) {
      setError(errorMessage(cause));
    }
  };

  return (
    <>
      <Section
        title="Plugins intégrés"
        description="Livrés avec Agion. Désactivé, un plugin disparaît de l'application."
      >
        <Toggle
          checked={draft.ui.token_counter}
          onChange={(token_counter) =>
            update((config) => ({ ...config, ui: { ...config.ui, token_counter } }))
          }
          label="Compteur de tokens"
          description="En haut de chaque conversation : tokens envoyés, écrits et lus en cache. Un clic donne le détail par model et le coût."
        />
        <Toggle
          checked={draft.ui.cache_meter}
          onChange={(cache_meter) =>
            update((config) => ({ ...config, ui: { ...config.ui, cache_meter } }))
          }
          label="Minuteur du cache"
          description="En haut de chaque conversation : ce que le provider garde en cache, et le temps qu'il reste avant qu'il l'oublie. Rien pour un model local, dont le cache n'expire pas."
        />
      </Section>

      <Section
        title="Plugins installés"
        description="Un plugin réunit des skills et des serveurs MCP. Il est installé désactivé : regarde ce qu'il lance, puis active-le. Un serveur MCP est un programme qui tourne avec tes droits, hors du sandbox."
      >
        {plugins?.length === 0 && <p className="hint">Aucun plugin pour l'instant.</p>}
        {plugins?.map((plugin) => {
          const settings = settingsOf(plugin.name);
          const missing = plugin.variables.filter((name) => !settings.variables[name]);
          return (
            <div className="plugin" key={plugin.name}>
              <Toggle
                checked={settings.enabled}
                onChange={(enabled) => patch(plugin.name, { enabled })}
                label={plugin.version ? `${plugin.name} ${plugin.version}` : plugin.name}
                description={plugin.description || contents(plugin)}
              />
              {plugin.servers.length > 0 && (
                <ul className="plugin__runs" aria-label={`Ce que lance ${plugin.name}`}>
                  {plugin.servers.map((server) => (
                    <li key={server.name}>
                      <code>{server.runs}</code>
                    </li>
                  ))}
                </ul>
              )}
              {settings.enabled &&
                plugin.variables.map((name) => (
                  <Field key={name} label={name}>
                    <input
                      type="password"
                      autoComplete="off"
                      spellCheck={false}
                      value={settings.variables[name] ?? ""}
                      onChange={(event) =>
                        patch(plugin.name, {
                          variables: { ...settings.variables, [name]: event.target.value },
                        })
                      }
                    />
                  </Field>
                ))}
              {settings.enabled && missing.length > 0 && (
                <p className="hint">
                  Un serveur qui attend une valeur ne démarre pas tant qu'elle est vide.
                </p>
              )}
              <details className="plugin__details">
                <summary>{contents(plugin)}</summary>
                <ul>
                  {plugin.skills.map((skill) => (
                    <li key={skill.name}>
                      <strong>{skill.name}</strong> {skill.description}
                    </li>
                  ))}
                </ul>
                {plugin.ignored.length > 0 && (
                  <p className="hint">
                    Non pris en charge par Agion : {plugin.ignored.map(told).join(", ")}.
                  </p>
                )}
                <p className="hint">Source : {plugin.source}</p>
              </details>
              <div className="row">
                <button
                  type="button"
                  className="link"
                  disabled={busy}
                  onClick={() => void install(plugin.source)}
                >
                  Mettre à jour
                </button>
                <button
                  type="button"
                  className="link"
                  disabled={busy}
                  onClick={() => void remove(plugin.name)}
                >
                  Supprimer
                </button>
              </div>
            </div>
          );
        })}
      </Section>

      <Section
        title="Installer un plugin"
        description="Depuis GitHub, un autre dépôt Git en https, ou un dossier de l'ordinateur. Agion lit le format ouvert Agent Plugins et les plugins faits pour Claude Code ou Codex. N'installe que ce qui vient de quelqu'un de confiance."
      >
        <form
          className="row"
          onSubmit={(event) => {
            event.preventDefault();
            void install(source);
          }}
        >
          <input
            aria-label="Adresse du plugin"
            placeholder="auteur/dépôt"
            spellCheck={false}
            value={source}
            onChange={(event) => setSource(event.target.value)}
          />
          <button
            type="submit"
            className="button button--primary"
            disabled={busy || !source.trim()}
          >
            {busy ? "Installation…" : "Installer"}
          </button>
          <button type="button" className="button" disabled={busy} onClick={() => void browse()}>
            <FolderOpen size={15} aria-hidden />
            Dossier…
          </button>
        </form>
        {found.length > 0 && (
          <>
            <p className="hint">Il y a plusieurs plugins ici. Lequel installer ?</p>
            <ul className="choices" aria-label="Plugins trouvés">
              {found.map((item) => (
                <li key={item.source}>
                  <button
                    type="button"
                    className="choice"
                    disabled={busy}
                    onClick={() => void install(item.source)}
                  >
                    <span className="choice__name">{item.name}</span>
                    <span className="choice__meta">{item.description}</span>
                  </button>
                </li>
              ))}
            </ul>
          </>
        )}
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
      </Section>
    </>
  );
}
