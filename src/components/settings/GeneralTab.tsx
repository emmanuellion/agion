import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import type { AppInfo, ChatWidth, Theme } from "../../lib/types";
import { Section, Segmented, patchAgent, type TabProps } from "./fields";

const THEMES: Array<{ id: Theme; label: string }> = [
  { id: "system", label: "Comme le système" },
  { id: "light", label: "Clair" },
  { id: "dark", label: "Sombre" },
];

const WIDTHS: Array<{ id: ChatWidth; label: string }> = [
  { id: "narrow", label: "Étroite" },
  { id: "medium", label: "Moyenne" },
  { id: "large", label: "Large" },
];

export function GeneralTab({
  draft,
  update,
  expert,
  appInfo,
}: TabProps & { appInfo: AppInfo | null }) {
  const pickWorkspace = async () => {
    const picked = await open({ multiple: false, directory: true });
    if (typeof picked === "string") patchAgent(update, { workspace: picked });
  };

  const folders: Array<[string, string | null | undefined]> = [
    ["Données de l'application", appInfo?.data_dir],
    ["Espace de travail", appInfo?.workspace],
    ["Modèles", appInfo?.models_dir],
    ["Journaux du serveur", appInfo?.logs_dir],
    ["Journal d'audit", appInfo?.audit_log],
  ];

  return (
    <>
      <Section title="Apparence">
        <div className="field">
          <span className="field__label">Thème</span>
          <Segmented
            label="Thème"
            value={draft.ui.theme}
            options={THEMES}
            onChange={(theme) => update((config) => ({ ...config, ui: { ...config.ui, theme } }))}
          />
        </div>
        <div className="field">
          <span className="field__label">Largeur de la conversation</span>
          <Segmented
            label="Largeur de la conversation"
            value={draft.ui.chat_width}
            options={WIDTHS}
            onChange={(chat_width) =>
              update((config) => ({
                ...config,
                ui: { ...config.ui, chat_width },
              }))
            }
          />
          <span className="hint">Elle ne dépasse jamais la fenêtre.</span>
        </div>
      </Section>

      <Section
        title="Espace de travail"
        description="Dossier par défaut des nouvelles conversations. Chacune peut choisir le sien dans la barre du haut."
      >
        <div className="field-row">
          <input
            value={draft.agent.workspace}
            aria-label="Espace de travail"
            spellCheck={false}
            onChange={(event) => patchAgent(update, { workspace: event.target.value })}
          />
          <button type="button" className="button" onClick={() => void pickWorkspace()}>
            Choisir
          </button>
        </div>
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
