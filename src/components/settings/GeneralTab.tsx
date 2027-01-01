import { useEffect, useState } from "react";
import { disable, enable, isEnabled } from "@tauri-apps/plugin-autostart";
import type { AppInfo, Config } from "../../lib/types";
import { errorMessage } from "../../lib/api";
import { REMOTE } from "../../lib/host";
import { chime } from "../../lib/chime";
import { MeaningSearch } from "./MeaningSearch";
import { Phone } from "./Phone";
import { Select } from "../ui/Select";
import { Field, Section, Toggle, type TabProps } from "./fields";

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
  return (
    <>
      <Section>
        <Field
          label="Langue de l'interface"
          hint="L'agent, lui, répond dans la langue de tes messages."
        >
          <Select
            value={draft.ui.language}
            options={LANGUAGES}
            onChange={(language) =>
              update((config) => ({ ...config, ui: { ...config.ui, language } }))
            }
          />
        </Field>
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

      {!REMOTE && (
        <Section
          title="Démarrage et arrière-plan"
          description="Pour que les tâches planifiées partent et que ton téléphone puisse demander du travail, sans garder la fenêtre ouverte."
        >
          <LoginToggle />
          <Toggle
            checked={draft.ui.keep_running}
            onChange={(keep_running) =>
              update((config) => ({ ...config, ui: { ...config.ui, keep_running } }))
            }
            label="Garder Agion actif quand je ferme la fenêtre"
            description="Tant qu'une tâche planifiée est active ou que le téléphone est relié, fermer la fenêtre ne quitte plus Agion. Une icône reste dans la barre des menus ou la zone de notification, pour le rouvrir ou le quitter."
          />
        </Section>
      )}

      <MeaningSearch />

      {!REMOTE && (expert || draft.phone.enabled) && <Phone draft={draft} update={update} />}

      {!REMOTE && <Discord draft={draft} update={update} />}

      <Section title={REMOTE ? undefined : "Mises à jour"}>
        {!REMOTE && (
          <Toggle
            checked={draft.ui.auto_update}
            onChange={(auto_update) =>
              update((config) => ({ ...config, ui: { ...config.ui, auto_update } }))
            }
            label="Télécharger les nouvelles versions"
            description="Agion interroge la page de ses versions sur GitHub, au démarrage puis toutes les six heures. Rien ne s'installe sans ton clic."
          />
        )}
        <div className="action">
          <span className="field__label">Version</span>
          <span className="action__value">
            Agion {appInfo?.version ?? ""}, {appInfo?.os} {appInfo?.arch}
          </span>
        </div>
      </Section>
    </>
  );
}

/** What others see of Agion on the Discord profile. */
function Discord({ draft: { ui }, update }: Pick<TabProps, "draft" | "update">) {
  const patch = (change: Partial<Config["ui"]>) =>
    update((config) => ({ ...config, ui: { ...config.ui, ...change } }));
  return (
    <Section title="Discord">
      <Toggle
        checked={ui.discord}
        onChange={(discord) => patch({ discord })}
        label="Afficher Agion sur mon profil Discord"
        description="Ceux qui voient ton profil voient qu'Agion est ouvert, et depuis quand. L'application Discord doit être lancée sur cet ordinateur."
      />
      {ui.discord && (
        <>
          <Field
            label="ID de l'application Discord"
            hint="Crée une application nommée Agion sur discord.com/developers/applications, puis copie son « Application ID ». Son nom et son icône sont ceux que Discord affiche."
          >
            <input
              value={ui.discord_app}
              inputMode="numeric"
              placeholder="1234567890123456789"
              onChange={(event) => patch({ discord_app: event.target.value.replace(/\D/g, "") })}
            />
          </Field>
          {!ui.discord_app && (
            <p className="hint">Sans cet ID, rien n'apparaît encore sur Discord.</p>
          )}
          <Toggle
            checked={ui.discord_status}
            onChange={(discord_status) => patch({ discord_status })}
            label="Montrer si l'agent travaille"
            description="Affiche « L'agent travaille » ou « En pause »."
          />
          {ui.discord_status && (
            <Toggle
              checked={ui.discord_project}
              onChange={(discord_project) => patch({ discord_project })}
              label="Montrer le nom du projet"
              description="Ajoute le nom du dossier où l'agent travaille. Tes messages et tes fichiers ne sont jamais montrés."
            />
          )}
        </>
      )}
    </Section>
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
