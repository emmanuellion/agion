import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { REMOTE } from "../../lib/host";
import { api, errorMessage } from "../../lib/api";
import { language } from "../../lib/i18n";
import { formatBytes } from "../../lib/format";
import type { AppInfo, Storage, StoredModel } from "../../lib/types";
import { ConfirmDialog, type Confirmation } from "../ui/ConfirmDialog";
import { Section, type TabProps } from "./fields";

/** What each part holds; `lost`, for those emptied from here, is what goes with it. */
const PARTS: Record<string, { name: string; about: string; lost?: string }> = {
  conversations: {
    name: "Conversations",
    about: "Leurs messages et leurs pièces jointes. Pour en retirer, supprime-les de la liste.",
  },
  worktrees: {
    name: "Dossiers à part",
    about: "Les copies de projet (git worktree). Chacune part avec sa conversation.",
  },
  voice: {
    name: "Dictée",
    about: "Le model qui écrit ce que tu dis.",
    lost: "La dictée ne marchera plus. Pour la remettre, il faudra la télécharger à nouveau dans la page « Voix ».",
  },
  search: {
    name: "Recherche par le sens",
    about: "Son model, et ce qu'il a lu de tes conversations.",
    lost: "La recherche ne trouvera plus que les mots exacts. Pour la remettre, il faudra la télécharger à nouveau dans la page « Général ».",
  },
  pictures: {
    name: "Images de l'agent",
    about: "Ses captures d'écran et ses aperçus. Ils s'effacent seuls après 30 jours.",
    lost: "Tes conversations n'afficheront plus ces images. Leur texte reste.",
  },
  backups: {
    name: "Fichiers d'avant les modifications",
    about:
      "Ils servent à annuler ce que l'agent a changé. Au-delà de 512 Mo, les plus vieux s'effacent.",
    lost: "Tu ne pourras plus voir ni annuler ce que l'agent a déjà changé. Tes fichiers actuels ne bougent pas.",
  },
  kv: {
    name: "Conversations lues par le model local",
    about: "Elles lui évitent de tout relire. Au-delà de 10 Go, les plus vieilles s'effacent.",
    lost: "Le model local relira chaque conversation en entier à sa prochaine reprise. Tes conversations ne bougent pas.",
  },
  browser: {
    name: "Navigateur de l'agent",
    about: "Ses cookies et ses pages gardées.",
    lost: "L'agent sera déconnecté des sites où tu l'avais connecté.",
  },
  other: {
    name: "Le reste",
    about: "Tes réglages, la mémoire, les skills, les plugins et les journaux.",
  },
};

export function StorageTab({
  update,
  expert,
  appInfo,
  onRefreshModels,
}: Pick<TabProps, "update" | "expert"> & {
  appInfo: AppInfo | null;
  onRefreshModels: (everywhere?: boolean) => Promise<void>;
}) {
  const folders: Array<[string, string | null | undefined]> = [
    ["Données de l'application", appInfo?.data_dir],
    ["Workspace", appInfo?.workspace],
    ["Models", appInfo?.models_dir],
    ["Journaux du serveur", appInfo?.logs_dir],
    ["Journal d'audit", appInfo?.audit_log],
  ];
  const [storage, setStorage] = useState<Storage | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** The row being deleted. */
  const [busy, setBusy] = useState<string | null>(null);
  const [request, setRequest] = useState<Confirmation | null>(null);

  useEffect(() => {
    let left = false;
    api.getStorage().then(
      (found) => !left && setStorage(found),
      (cause) => !left && setError(errorMessage(cause)),
    );
    return () => {
      left = true;
    };
  }, []);

  const act = async (row: string, action: () => Promise<Storage>) => {
    setBusy(row);
    setError(null);
    try {
      setStorage(await action());
      return true;
    } catch (cause) {
      setError(errorMessage(cause));
      return false;
    } finally {
      setBusy(null);
    }
  };

  const removeModel = async (model: StoredModel) => {
    if (!(await act(model.path, () => api.deleteModel(model.path)))) return;
    // The backend took it out of the settings: the copy being edited must not put it back.
    update((config) =>
      config.model_path === model.path ? { ...config, model_path: null } : config,
    );
    await onRefreshModels();
  };

  const uninstall = (everything: boolean) => {
    setError(null);
    api.uninstall(everything, language === "en").catch((cause) => setError(errorMessage(cause)));
  };

  const models = storage?.models ?? [];
  const parts = storage?.parts ?? [];

  return (
    <>
      <Section
        title="Place occupée"
        description="Tout ce qu'Agion garde sur cet ordinateur. Rien n'est supprimé sans ton accord."
      >
        {storage ? (
          <p className="storage-total">
            <strong>{formatBytes(storage.total)}</strong> au total
          </p>
        ) : (
          !error && (
            <p className="hint" role="status">
              Calcul en cours…
            </p>
          )
        )}
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        {models.length + parts.length > 0 && (
          <ul className="storage-list">
            {models.map((model) => (
              <Row
                key={model.path}
                name={model.name}
                about={
                  model.shared
                    ? "Model local. Le même fichier est aussi ailleurs sur ton disque : le supprimer ici ne libère pas de place."
                    : model.current
                      ? "Model local, celui de tes réglages."
                      : "Model local."
                }
                size={model.size}
                action="Supprimer"
                busy={busy === model.path}
                disabled={busy !== null}
                onAct={() =>
                  setRequest({
                    title: `Supprimer « ${model.name} » ?`,
                    body: [
                      model.current &&
                        "C'est le model local de tes réglages : il s'arrête s'il est en train de répondre, et tu devras en choisir un autre.",
                      model.shared
                        ? "Le même fichier, ailleurs sur ton disque, reste en place."
                        : "Le fichier est effacé pour de bon. Pour t'en resservir, il faudra le télécharger à nouveau.",
                    ]
                      .filter(Boolean)
                      .join(" "),
                    confirmLabel: "Supprimer le model",
                    danger: true,
                    onConfirm: () => void removeModel(model),
                  })
                }
              />
            ))}
            {parts.map(({ id, size, can_empty }) => {
              const part = PARTS[id] ?? PARTS.other;
              const { name, lost } = part;
              return (
                <Row
                  key={id}
                  name={name}
                  about={part.about}
                  size={size}
                  action="Vider"
                  busy={busy === id}
                  disabled={busy !== null}
                  onAct={
                    can_empty && lost
                      ? () =>
                          setRequest({
                            title: `Vider « ${name} » ?`,
                            body: lost,
                            confirmLabel: "Vider",
                            danger: true,
                            onConfirm: () => void act(id, () => api.emptyStorage(id)),
                          })
                      : undefined
                  }
                />
              );
            })}
          </ul>
        )}
      </Section>

      <Section
        title="Journal des erreurs"
        description="Agion y note ses pannes. Si quelque chose ne marche pas, c'est le fichier à regarder ou à envoyer. Tes API keys en sont retirées."
      >
        <div className="storage-journal">
          <button
            type="button"
            className="button"
            disabled={!storage?.journal}
            onClick={() =>
              void api
                .openLocalPath(storage!.journal, null)
                .catch((cause) => setError(errorMessage(cause)))
            }
          >
            Ouvrir le journal
          </button>
          {!REMOTE && (
            <button
              type="button"
              className="button"
              disabled={!storage?.journal}
              onClick={() =>
                void revealItemInDir(storage!.journal).catch((cause) =>
                  setError(errorMessage(cause)),
                )
              }
            >
              Montrer le fichier
            </button>
          )}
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
                  {REMOTE && path ? (
                    path
                  ) : path ? (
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

      {!REMOTE && (
        <Section
          title="Désinstaller Agion"
          description={
            appInfo?.os === "windows"
              ? "Dans les paramètres de Windows, « Applications installées », puis Agion."
              : "Agion se ferme, puis part à la Corbeille. Les fichiers de tes projets ne bougent pas."
          }
        >
          {appInfo?.os === "macos" && (
            <div className="storage-journal">
              <button
                type="button"
                className="button"
                onClick={() =>
                  setRequest({
                    title: "Désinstaller Agion ?",
                    body: "Agion se ferme et arrête ce qui est en cours. Tes conversations, tes réglages et tes models restent sur cet ordinateur, pour une prochaine installation.",
                    confirmLabel: "Désinstaller",
                    danger: true,
                    onConfirm: () => uninstall(false),
                  })
                }
              >
                Garder mes données
              </button>
              <button
                type="button"
                className="button button--danger"
                onClick={() =>
                  setRequest({
                    title: "Désinstaller Agion et tout supprimer ?",
                    body: "Agion se ferme et arrête ce qui est en cours. Conversations, réglages, API keys, mémoire et models partent aussi à la Corbeille, avec les dossiers à part (git worktree) et leurs changements non commités.",
                    confirmLabel: "Tout supprimer",
                    danger: true,
                    onConfirm: () => uninstall(true),
                  })
                }
              >
                Tout supprimer
              </button>
            </div>
          )}
        </Section>
      )}

      {/* Out of the page, whose styles are not for a dialog. */}
      {request &&
        createPortal(
          <ConfirmDialog request={request} onClose={() => setRequest(null)} />,
          document.body,
        )}
    </>
  );
}

/** What takes room, how much, and the button that gives it back when there is one. */
function Row({
  name,
  about,
  size,
  action,
  busy,
  disabled,
  onAct,
}: {
  name: string;
  about: string;
  size: number;
  action: string;
  busy: boolean;
  disabled: boolean;
  onAct?: () => void;
}) {
  return (
    <li>
      <div className="storage-list__what">
        <strong>{name}</strong>
        <span className="hint">{about}</span>
      </div>
      <span className="storage-list__size">{formatBytes(size)}</span>
      {onAct && (
        <button
          type="button"
          className="button button--small"
          aria-label={`${action} ${name}`}
          disabled={disabled}
          onClick={onAct}
        >
          {busy ? "Suppression" : action}
        </button>
      )}
    </li>
  );
}
