import { useEffect, useState } from "react";
import { disable, enable, isEnabled } from "@tauri-apps/plugin-autostart";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import type { AppInfo, Config } from "../../lib/types";
import { errorMessage } from "../../lib/api";
import { chime } from "../../lib/chime";
import { MeaningSearch } from "./MeaningSearch";
import { Phone } from "./Phone";
import { Section, Segmented, Toggle, type TabProps } from "./fields";

const LANGUAGES: Array<{ id: Config["ui"]["language"]; label: string }> = [
  { id: "system", label: "Comme le système" },
  // Each in its own language: found by someone who does not read the other one.
  { id: "fr", label: "Français" },
  { id: "en", label: "English" },
];

export function GeneralTab({
  draft,
  update,
  expert,
  appInfo,
}: TabProps & { appInfo: AppInfo | null }) {
  const folders: Array<[string, string | null | undefined]> = [
    ["Données de l'application", appInfo?.data_dir],
    ["Workspace", appInfo?.workspace],
    ["Models", appInfo?.models_dir],
    ["Journaux du serveur", appInfo?.logs_dir],
    ["Journal d'audit", appInfo?.audit_log],
  ];

  return (
    <>
      <Section
        title="Langue de l'interface"
        description="L'agent, lui, répond dans la langue de tes messages."
      >
        <Segmented
          label="Langue de l'interface"
          value={draft.ui.language}
          options={LANGUAGES}
          onChange={(language) =>
            update((config) => ({ ...config, ui: { ...config.ui, language } }))
          }
        />
      </Section>

      <Section
        title="Démarrage et arrière-plan"
        description="Pour que les tâches planifiées partent à leur heure sans avoir à garder la fenêtre ouverte."
      >
        <LoginToggle />
        <Toggle
          checked={draft.ui.keep_running}
          onChange={(keep_running) =>
            update((config) => ({ ...config, ui: { ...config.ui, keep_running } }))
          }
          label="Garder Agion actif quand je ferme la fenêtre"
          description="Tant qu'une tâche planifiée est active, fermer la fenêtre ne quitte plus Agion. Une icône reste dans la barre des menus ou la zone de notification, pour le rouvrir ou le quitter."
        />
      </Section>

      <Section title="Sons" description="Pour savoir où en est l'agent sans regarder la fenêtre.">
        <Toggle
          checked={draft.ui.sounds}
          onChange={(sounds) => {
            // Heard at once, to know what is being turned on.
            if (sounds) chime("done");
            update((config) => ({ ...config, ui: { ...config.ui, sounds } }));
          }}
          label="Jouer un son à la fin d'une réponse"
          description="Un autre son prévient quand l'agent attend ta validation."
        />
      </Section>

      <MeaningSearch />

      {(expert || draft.phone.enabled) && <Phone draft={draft} update={update} />}

      <Section title="Mises à jour">
        <Toggle
          checked={draft.ui.auto_update}
          onChange={(auto_update) =>
            update((config) => ({ ...config, ui: { ...config.ui, auto_update } }))
          }
          label="Télécharger les nouvelles versions"
          description="Agion interroge la page de ses versions sur GitHub, au démarrage puis toutes les six heures. Rien ne s'installe sans ton clic."
        />
      </Section>

      {expert && (
        <Section
          title="Emplacements"
          description="Conversations, réglages et mémoire restent dans ces dossiers, sur cet ordinateur."
        >
          <dl className="facts facts--paths">
            {folders.map(([label, path]) => (
              <div key={label}>
                <dt>{label}</dt>
                <dd title={path ?? ""}>
                  {path ? (
                    <button
                      type="button"
                      className="link"
                      onClick={() => void revealItemInDir(path).catch(() => undefined)}
                    >
                      {path}
                    </button>
                  ) : (
                    "Inconnu"
                  )}
                </dd>
              </div>
            ))}
          </dl>
        </Section>
      )}

      <p className="hint">
        Agion {appInfo?.version ?? ""}, {appInfo?.os} {appInfo?.arch}
      </p>
    </>
  );
}

/**
 * Whether the session opens Agion. The system keeps this, not the settings:
 * the switch shows what it says, and a change applies at once.
 */
function LoginToggle() {
  const [enabled, setEnabled] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    // Outside the app (tests, a browser) there is nothing to ask: the switch stays off.
    isEnabled()
      .then((on) => current && setEnabled(on))
      .catch(() => undefined);
    return () => {
      current = false;
    };
  }, []);

  const change = async (on: boolean) => {
    setError(null);
    try {
      await (on ? enable() : disable());
      setEnabled(await isEnabled());
    } catch (cause) {
      setError(errorMessage(cause));
    }
  };

  return (
    <>
      <Toggle
        checked={enabled}
        onChange={(on) => void change(on)}
        label="Lancer Agion à l'ouverture de session"
        description="Appliqué tout de suite, sans « Enregistrer ». Avec l'option ci-dessous et une tâche planifiée active, Agion démarre alors sans fenêtre."
      />
      {error && <p className="form-error">{error}</p>}
    </>
  );
}
