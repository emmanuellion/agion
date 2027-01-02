import { useCallback, useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, errorMessage } from "../../lib/api";
import { formatBytes, formatMoment, plural } from "../../lib/format";
import { told } from "../../lib/i18n";
import { useCopy } from "../../hooks/useCopy";
import type { Config, PassageStatus, SyncRoom, SyncStatus, SyncTest } from "../../lib/types";
import { Select } from "../ui/Select";
import { Field, NumberField, Section, Toggle, type TabProps } from "./fields";

/** How long the passage stays open, from the shortest to the longest. */
const DURATIONS = [
  { id: 15, label: "15 min" },
  { id: 60, label: "1 h" },
  { id: 120, label: "2 h" },
  { id: 240, label: "4 h" },
];

/** What the backend says when the server shows another identity than the known one. */
const CHANGED = "le serveur n'est plus celui que cet ordinateur connaît";

function CopyButton({ text, label }: { text: string; label: string }) {
  const { copied, failed, copy } = useCopy(text);
  return (
    <button type="button" className="button" onClick={() => void copy()} aria-live="polite">
      {copied ? "Copié" : failed ? "La copie a échoué" : label}
    </button>
  );
}

/** Conversations on the server, the passage to it, and the room it takes there. */
export function ServerTab({
  draft,
  update,
  saved,
  sessions,
  currentId,
}: Pick<TabProps, "draft" | "update"> & {
  /** The settings in use: the sync and the passage follow these, not the unsaved ones. */
  saved: Config;
  sessions: { id: string; title: string }[];
  currentId: string | null;
}) {
  const sync = draft.sync;
  const syncSaved = JSON.stringify(sync) === JSON.stringify(saved.sync);
  const passageSaved = JSON.stringify(draft.passage) === JSON.stringify(saved.passage);
  const [status, setStatus] = useState<SyncStatus | null>(null);
  const [testResult, setTestResult] = useState<SyncTest | null>(null);
  const [testError, setTestError] = useState<string | null>(null);
  const [testing, setTesting] = useState(false);
  const [syncNowError, setSyncNowError] = useState<string | null>(null);
  const [syncingNow, setSyncingNow] = useState(false);
  const [publicKey, setPublicKey] = useState<string | null>(null);
  const [keyError, setKeyError] = useState<string | null>(null);

  const [room, setRoom] = useState<SyncRoom | null>(null);
  const [roomError, setRoomError] = useState<string | null>(null);
  const [roomLoading, setRoomLoading] = useState(false);
  const [showAllKept, setShowAllKept] = useState(false);
  const [restoringId, setRestoringId] = useState<string | null>(null);

  const [passage, setPassage] = useState<PassageStatus | null>(null);
  const [passageError, setPassageError] = useState<string | null>(null);
  const [passphrase, setPassphrase] = useState("");
  const [chosenSession, setChosenSession] = useState(() => currentId ?? sessions[0]?.id ?? "");
  const [minutes, setMinutes] = useState(60);
  const [opening, setOpening] = useState(false);
  const [closing, setClosing] = useState(false);
  const [now, setNow] = useState(() => Date.now());

  const patchSync = (patch: Partial<typeof sync>) =>
    update((config) => ({ ...config, sync: { ...config.sync, ...patch } }));
  const patchPassage = (patch: Partial<typeof draft.passage>) =>
    update((config) => ({ ...config, passage: { ...config.passage, ...patch } }));

  // Live status, like the other backend events in useBackend.
  useEffect(() => {
    const syncSubscription = listen<SyncStatus>("agion://sync", (event) =>
      setStatus(event.payload),
    );
    const passageSubscription = listen<PassageStatus>("agion://passage", (event) =>
      setPassage(event.payload),
    );
    return () => {
      void syncSubscription.then((unlisten) => unlisten());
      void passageSubscription.then((unlisten) => unlisten());
    };
  }, []);

  // Asked again once other settings are saved.
  const { device } = saved.sync;
  useEffect(() => {
    let left = false;
    api.syncKey().then(
      (found) => {
        if (left) return;
        setPublicKey(found);
        setKeyError(null);
      },
      (cause) => !left && setKeyError(errorMessage(cause)),
    );
    return () => {
      left = true;
    };
  }, [device]);
  useEffect(() => {
    let left = false;
    api.syncStatus().then(
      (found) => !left && setStatus(found),
      () => undefined,
    );
    return () => {
      left = true;
    };
  }, [saved.sync]);
  useEffect(() => {
    let left = false;
    api.getPassage().then(
      (found) => !left && setPassage(found),
      (cause) => !left && setPassageError(errorMessage(cause)),
    );
    return () => {
      left = true;
    };
  }, [saved.passage]);

  const loadRoom = useCallback(async () => {
    setRoomLoading(true);
    setRoomError(null);
    try {
      setRoom(await api.syncRoom());
    } catch (cause) {
      setRoomError(errorMessage(cause));
    } finally {
      setRoomLoading(false);
    }
  }, []);

  // The room on the server is only asked for when the sync is on.
  const place = saved.sync.enabled ? JSON.stringify(saved.sync) : null;
  useEffect(() => {
    setRoom(null);
    if (place) void loadRoom();
  }, [place, loadRoom]);

  const passageOpen = passage?.open && passage.open.until > now ? passage.open : null;
  const openUntil = passage?.open?.until;
  // The remaining time only ticks while the passage is open, every 15 seconds.
  useEffect(() => {
    setNow(Date.now());
    if (!openUntil) return;
    const timer = window.setInterval(() => setNow(Date.now()), 15_000);
    return () => window.clearInterval(timer);
  }, [openUntil]);

  const test = async () => {
    setTesting(true);
    setTestError(null);
    setTestResult(null);
    try {
      // The settings on screen, even before they are saved.
      const result = await api.syncTest(draft.sync);
      if (result.ok) {
        setTestResult(result);
      } else {
        setTestError(
          told(result.error ?? "") || "Le test a échoué. Vérifie les réglages du serveur.",
        );
      }
    } catch (cause) {
      setTestError(errorMessage(cause));
    } finally {
      setTesting(false);
    }
  };

  const syncNow = async () => {
    setSyncingNow(true);
    setSyncNowError(null);
    try {
      setStatus(await api.syncNow());
    } catch (cause) {
      setSyncNowError(errorMessage(cause));
    } finally {
      setSyncingNow(false);
    }
  };

  const restore = async (id: string) => {
    setRestoringId(id);
    setRoomError(null);
    try {
      setRoom(await api.syncRestore(id));
    } catch (cause) {
      setRoomError(errorMessage(cause));
    } finally {
      setRestoringId(null);
    }
  };

  const openPassage = async () => {
    const given = passphrase;
    // Cleared from state right away, whether the opening works or not.
    setPassphrase("");
    setOpening(true);
    setPassageError(null);
    try {
      setPassage(await api.openPassage(chosenSession, minutes, given));
    } catch (cause) {
      setPassageError(errorMessage(cause));
    } finally {
      setOpening(false);
    }
  };

  const closePassage = async () => {
    setClosing(true);
    setPassageError(null);
    try {
      setPassage(await api.closePassage());
    } catch (cause) {
      setPassageError(errorMessage(cause));
    } finally {
      setClosing(false);
    }
  };

  const forget = async () => {
    try {
      await api.syncForget(draft.sync);
      await test();
    } catch (cause) {
      setTestError(errorMessage(cause));
    }
  };

  const kept = useMemo(() => [...(room?.sessions ?? [])].sort((a, b) => b.size - a.size), [room]);
  const shownKept = showAllKept ? kept : kept.slice(0, 10);
  const openTitle =
    sessions.find((session) => session.id === passageOpen?.session_id)?.title ??
    "Conversation sans titre";
  const remainingMinutes = passageOpen
    ? Math.max(0, Math.ceil((passageOpen.until - now) / 60_000))
    : 0;
  const key = passage?.key;
  const keyPath = saved.passage.key;
  const installLine = `curl -fsSL https://raw.githubusercontent.com/emmanuellion/agion/main/scripts/vps/installer.sh | sudo bash -s -- '${publicKey}'`;
  // Most people never need it: folded until it is set up.
  const bridged = Boolean(saved.passage.host || saved.passage.key || passageOpen);

  const changed = [testError, status?.phase === "error" && told(status.error ?? "")].some(
    (error) => error && error.toLowerCase().includes(told(CHANGED).toLowerCase()),
  );

  return (
    <>
      <Section
        title="Conversations entre ordinateurs"
        description="Seul le stockage de tes conversations est sur le serveur. L'agent travaille toujours ici, sur cet ordinateur."
      >
        <Toggle
          checked={sync.enabled}
          onChange={(enabled) => patchSync({ enabled })}
          label="Synchroniser mes conversations"
          description="Tes conversations sont gardées sur ton serveur, pour les retrouver sur tes autres ordinateurs."
        />

        <Field label="Serveur" hint="L'adresse de ton serveur." wide>
          <input
            type="text"
            value={sync.host}
            onChange={(event) => patchSync({ host: event.target.value })}
          />
        </Field>

        <details className="server-details">
          <summary>Port, utilisateur et dossier</summary>
          <NumberField
            label="Port"
            value={sync.port}
            min={1}
            max={65535}
            onChange={(port) => patchSync({ port })}
          />
          <Field label="Utilisateur">
            <input
              type="text"
              value={sync.user}
              onChange={(event) => patchSync({ user: event.target.value })}
            />
          </Field>
          <Field label="Dossier" wide>
            <input
              type="text"
              value={sync.folder}
              onChange={(event) => patchSync({ folder: event.target.value })}
            />
          </Field>
        </details>

        <Field
          label="Nom de cet ordinateur"
          hint="C'est ce nom qui dit, sur le serveur, quelles conversations viennent d'ici."
        >
          <input
            type="text"
            value={sync.device}
            onChange={(event) => patchSync({ device: event.target.value })}
          />
        </Field>

        <Field label="Clé publique de cet ordinateur" wide group>
          {keyError ? (
            <p className="form-error" role="alert">
              {keyError}
            </p>
          ) : (
            <code className="server-install">{publicKey ?? "Chargement…"}</code>
          )}
        </Field>
        {publicKey && (
          <>
            <p className="hint">
              Pour préparer le serveur (Debian ou Ubuntu), connecte-toi dessus et colle cette ligne.
              Elle contient déjà la clé de cet ordinateur : relance celle de chaque ordinateur.
            </p>
            <code className="server-install">{installLine}</code>
            <div className="server-actions">
              <CopyButton text={publicKey} label="Copier la clé publique" />
              <CopyButton text={installLine} label="Copier la commande" />
            </div>
          </>
        )}

        <div className="server-actions">
          <button type="button" className="button" disabled={testing} onClick={() => void test()}>
            {testing ? "Test en cours" : "Tester la connexion"}
          </button>
          <button
            type="button"
            className="button"
            disabled={!saved.sync.enabled || !syncSaved || syncingNow}
            onClick={() => void syncNow()}
          >
            {syncingNow ? "Synchronisation en cours" : "Synchroniser maintenant"}
          </button>
        </div>

        {!syncSaved ? (
          <p className="hint" role="status">
            Enregistre les réglages pour que la synchronisation les suive.
          </p>
        ) : !sync.enabled || status?.phase === "off" ? (
          <p className="hint" role="status">
            Désactivée. Tes conversations restent sur cet ordinateur.
          </p>
        ) : !status ? (
          <p className="hint" role="status">
            Chargement…
          </p>
        ) : status.phase === "idle" ? (
          <p className="hint" role="status">
            {status.last
              ? `À jour. Dernière synchronisation : ${formatMoment(status.last)}.`
              : "À jour."}
          </p>
        ) : status.phase === "working" ? (
          <p className="hint" role="status">
            Synchronisation en cours…
          </p>
        ) : status.phase === "offline" ? (
          <p className="hint" role="status">
            {`Hors ligne. Agion marche normalement et enverra plus tard. En attente : ${plural(status.waiting, "conversation")}.`}
          </p>
        ) : (
          <p className="form-error" role="alert">
            {told(status.error ?? "") || "La synchronisation a échoué."}
          </p>
        )}

        {testResult && (
          <p className="hint" role="status">
            {`Connexion réussie. Empreinte du serveur : ${testResult.fingerprint ?? "inconnue"}. Espace libre : ${formatBytes(testResult.free)} sur ${formatBytes(testResult.total)}.`}
          </p>
        )}
        {testError && (
          <p className="form-error" role="alert">
            {testError}
          </p>
        )}
        {changed && (
          <div className="server-actions">
            <button type="button" className="button" onClick={() => void forget()}>
              Oublier l'ancienne empreinte
            </button>
          </div>
        )}
        {syncNowError && (
          <p className="form-error" role="alert">
            {syncNowError}
          </p>
        )}
      </Section>

      <Section
        title="Espace sur le serveur"
        description="Ce que tes conversations prennent sur le serveur. La corbeille garde les conversations supprimées pendant 30 jours."
      >
        {!sync.enabled ? (
          <p className="hint" role="status">
            Active la synchronisation pour voir l'espace sur le serveur.
          </p>
        ) : roomError ? (
          <>
            <p className="form-error" role="alert">
              {roomError}
            </p>
            <div className="server-actions">
              <button
                type="button"
                className="button"
                disabled={roomLoading}
                onClick={() => void loadRoom()}
              >
                Réessayer
              </button>
            </div>
          </>
        ) : !room ? (
          <p className="hint" role="status">
            {place ? "Chargement…" : "Enregistre les réglages pour voir l'espace sur le serveur."}
          </p>
        ) : (
          <>
            <p className="storage-total">
              <strong>{formatBytes(room.used)}</strong> pris sur {formatBytes(room.total)},{" "}
              {formatBytes(room.free)} libre
            </p>
            {kept.length + room.trash.length === 0 ? (
              <p className="hint" role="status">
                Aucune conversation sur le serveur pour le moment.
              </p>
            ) : (
              <>
                {kept.length > 0 && (
                  <>
                    <ul className="storage-list">
                      {shownKept.map((item) => (
                        <li key={item.id}>
                          <div className="storage-list__what">
                            <strong>{item.title || "Conversation sans titre"}</strong>
                            <span className="hint">
                              {`${item.device} · ${formatMoment(item.at)}.`}
                            </span>
                          </div>
                          <span className="storage-list__size">{formatBytes(item.size)}</span>
                        </li>
                      ))}
                    </ul>
                    {kept.length > 10 && (
                      <div className="server-actions">
                        <button
                          type="button"
                          className="button"
                          onClick={() => setShowAllKept((shown) => !shown)}
                        >
                          {showAllKept
                            ? "Voir moins de conversations"
                            : `Voir toutes les conversations (${kept.length})`}
                        </button>
                      </div>
                    )}
                  </>
                )}
                {room.trash.length > 0 && (
                  <>
                    <p className="server-subtitle">
                      <strong>Corbeille (30 jours)</strong>
                    </p>
                    <ul className="storage-list">
                      {room.trash.map((item) => (
                        <li key={item.id}>
                          <div className="storage-list__what">
                            <strong>{item.title || "Conversation sans titre"}</strong>
                            <span className="hint">
                              {`${item.device} · Supprimée : ${formatMoment(item.at)}.`}
                            </span>
                          </div>
                          <span className="storage-list__size">{formatBytes(item.size)}</span>
                          <button
                            type="button"
                            className="button button--small"
                            aria-label={`Restaurer ${item.title || "Conversation sans titre"}`}
                            disabled={restoringId !== null}
                            onClick={() => void restore(item.id)}
                          >
                            {restoringId === item.id ? "Restauration" : "Restaurer"}
                          </button>
                        </li>
                      ))}
                    </ul>
                  </>
                )}
              </>
            )}
          </>
        )}
      </Section>

      <Section
        title="Pont vers le serveur"
        description="Facultatif, et inutile pour synchroniser. Le pont laisse l'agent d'une conversation administrer ton serveur, pour un temps limité. Avec Claude Code et Codex, il sert à partir du message suivant."
      >
        <details className="server-details" open={bridged}>
          <summary>Configurer le pont</summary>
          <Field label="Serveur du pont" wide>
            <input
              type="text"
              value={draft.passage.host}
              onChange={(event) => patchPassage({ host: event.target.value })}
            />
          </Field>
          <Field label="Chemin de la clé" hint="La clé privée qui ouvre le serveur." wide>
            <input
              type="text"
              value={draft.passage.key}
              onChange={(event) => patchPassage({ key: event.target.value })}
            />
          </Field>

          {!passage ? (
            <p className="hint" role="status">
              Chargement…
            </p>
          ) : !key?.found ? (
            <p className="hint" role="status">
              {keyPath
                ? "Clé introuvable. Vérifie le chemin de la clé."
                : "Remplis ces deux champs et enregistre pour pouvoir ouvrir le pont."}
            </p>
          ) : !key.encrypted || key.in_agent || key.in_keychain ? (
            <div className="server-warning" role="status">
              <p>Cette clé ouvre le serveur même quand le pont est fermé.</p>
              {!key.encrypted && (
                <p>{`Protège la clé avec une phrase de passe : ssh-keygen -p -f ${keyPath}`}</p>
              )}
              {key.in_agent && <p>{`Retire la clé de l'agent : ssh-add -d ${keyPath}`}</p>}
              {key.in_keychain && (
                <p>
                  {`Retire UseKeychain yes et AddKeysToAgent yes de ~/.ssh/config, puis lance ssh-add --apple-use-keychain -d ${keyPath}`}
                </p>
              )}
            </div>
          ) : (
            <p className="hint" role="status">
              La clé est protégée par sa phrase de passe : elle ne sert que quand le pont est
              ouvert.
            </p>
          )}

          {passageError && (
            <p className="form-error" role="alert">
              {passageError}
            </p>
          )}

          {passageOpen ? (
            <>
              <p className="hint" role="status">
                {`Pont ouvert pour la conversation « ${openTitle} ». Temps restant : ${remainingMinutes} min.`}
              </p>
              <div className="server-actions">
                <button
                  type="button"
                  className="button"
                  disabled={closing}
                  onClick={() => void closePassage()}
                >
                  Fermer le pont
                </button>
              </div>
            </>
          ) : key?.found ? (
            <>
              <Field
                label="Conversation"
                hint="La seule dont l'agent aura accès au serveur."
                wide
                group
              >
                <Select
                  value={chosenSession}
                  options={sessions.map((session) => ({
                    id: session.id,
                    label: session.title,
                  }))}
                  onChange={setChosenSession}
                />
              </Field>
              <Field label="Durée">
                <Select value={minutes} options={DURATIONS} onChange={setMinutes} />
              </Field>
              <Field
                label="Phrase de passe"
                hint="La phrase de passe de la clé. Elle n'est jamais gardée."
                wide
              >
                <input
                  type="password"
                  autoComplete="off"
                  value={passphrase}
                  onChange={(event) => setPassphrase(event.target.value)}
                />
              </Field>
              <div className="server-actions">
                <button
                  type="button"
                  className="button"
                  disabled={
                    opening || !chosenSession || !passphrase || !passageSaved || !key?.found
                  }
                  onClick={() => void openPassage()}
                >
                  {opening ? "Ouverture" : "Ouvrir le pont"}
                </button>
              </div>
              {!passageSaved && (
                <p className="hint" role="status">
                  Enregistre les réglages avant d'ouvrir le pont.
                </p>
              )}
            </>
          ) : null}
        </details>
      </Section>
    </>
  );
}
