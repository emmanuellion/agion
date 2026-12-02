import { useEffect, useState } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import type { AppInfo, Theme } from "../../lib/types";
import { api } from "../../lib/api";
import { Section, Segmented, type TabProps } from "./fields";

const THEMES: Array<{ id: Theme; label: string }> = [
  { id: "system", label: "Comme le système" },
  { id: "light", label: "Clair" },
  { id: "dark", label: "Sombre" },
];

export function GeneralTab({ draft, update, appInfo }: TabProps & { appInfo: AppInfo | null }) {
  const [audit, setAudit] = useState("");
  useEffect(() => {
    api
      .getAuditTail(60)
      .then(setAudit)
      .catch(() => setAudit(""));
  }, []);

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
        <Segmented
          label="Thème"
          value={draft.ui.theme}
          options={THEMES}
          onChange={(theme) => update((config) => ({ ...config, ui: { ...config.ui, theme } }))}
        />
      </Section>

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

      <Section
        title="Journal d'audit"
        description="Chaque outil exécuté et chaque validation y sont consignés, les plus récents en bas."
      >
        <pre className="audit">{audit || "Aucune action enregistrée."}</pre>
      </Section>

      <p className="hint">
        Agion {appInfo?.version ?? ""}, {appInfo?.os} {appInfo?.arch}
      </p>
    </>
  );
}
