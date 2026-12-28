import { useCallback, useEffect, useState } from "react";
import type { ApiProbe, ApiProfile, ClaudeStatus } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { choiceOf, inUse } from "../../lib/models";
import { Field, Section } from "./fields";

/** Name of a new connection: `~/.claude-perso` gives "Claude Code perso". */
export function accountName(configDir: string): string {
  const folder = configDir.split(/[\\/]/).pop() ?? "";
  return ["Claude Code", folder.replace(/^\.?claude[-_.]*/i, "")].filter(Boolean).join(" ");
}

function SignIn({ configDir, onCheck }: { configDir: string; onCheck: () => void }) {
  return (
    <>
      <p className="hint">
        Claude Code est installé, mais pas connecté à un compte. Ouvre un terminal, lance{" "}
        <code>{configDir ? `CLAUDE_CONFIG_DIR="${configDir}" claude` : "claude"}</code> et
        connecte-toi, puis reviens ici.
      </p>
      <button type="button" className="button" onClick={onCheck}>
        Vérifier à nouveau
      </button>
    </>
  );
}

/** Proposes the accounts of Claude Code found on this computer. Shows nothing when it is not installed. */
export function ClaudeCodeOffer({
  connected,
  onConnect,
}: {
  /** Folders of the accounts already there. */
  connected: string[];
  onConnect: (configDir: string, model: string) => void;
}) {
  const [accounts, setAccounts] = useState<ClaudeStatus[] | null>(null);
  const [folder, setFolder] = useState("");
  const [connecting, setConnecting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const check = useCallback(async () => {
    setError(null);
    try {
      setAccounts(await api.claudeCodeAccounts());
    } catch (cause) {
      // Its folder can still be given by hand.
      setAccounts([]);
      setError(errorMessage(cause));
    }
  }, []);
  useEffect(() => void check(), [check]);
  if (!accounts) return null;

  const connect = async (find: () => Promise<string>) => {
    setConnecting(true);
    setError(null);
    try {
      const configDir = await find();
      onConnect(configDir, (await api.claudeCodeModels(configDir)).models[0]);
    } catch (cause) {
      setError(errorMessage(cause));
      setConnecting(false);
    }
  };
  /** The account of the folder typed, once it is one that can be used. */
  const typed = async () => {
    const status = await api.claudeCodeStatus(folder);
    if (!status) throw new Error("Claude Code n'est plus sur cet ordinateur.");
    if (connected.includes(status.config_dir)) throw new Error("Ce compte est déjà dans la liste.");
    if (!status.signed_in) throw new Error("Ce dossier n'est connecté à aucun compte.");
    return status.config_dir;
  };
  const pick = async () => {
    try {
      const picked = await api.pickFolder();
      if (picked) setFolder(picked);
    } catch {
      // The path can still be typed by hand.
    }
  };

  const offered = accounts.filter(
    (account) => account.signed_in && !connected.includes(account.config_dir),
  );
  const signedOut = connected.length === 0 && offered.length === 0;
  return (
    <Section
      title={connected.length ? "Autre compte Claude Code" : "Claude Code est sur cet ordinateur"}
      description="Agion peut lui confier tes conversations : il travaille avec ton compte, sans clé à copier."
    >
      {offered.length > 0 && (
        <ul className="starter-list">
          {offered.map((account) => (
            <li key={account.config_dir} className="allow-rule">
              <span>
                {accountName(account.config_dir)}
                <span className="hint">
                  {account.account}, {account.config_dir || "dossier par défaut"}
                </span>
              </span>
              <button
                type="button"
                className="button"
                aria-label={`Utiliser ${accountName(account.config_dir)}`}
                onClick={() => void connect(async () => account.config_dir)}
                disabled={connecting}
              >
                {connecting ? "Connexion" : "Utiliser"}
              </button>
            </li>
          ))}
        </ul>
      )}
      {signedOut && <SignIn configDir="" onCheck={() => void check()} />}
      <Field
        label="Dossier d'un autre compte"
        hint="Celui de CLAUDE_CONFIG_DIR, si Agion ne l'a pas trouvé."
      >
        <div className="field-row">
          <input
            value={folder}
            placeholder="~/.claude-perso"
            spellCheck={false}
            onChange={(event) => setFolder(event.target.value)}
          />
          <button type="button" className="button" onClick={() => void pick()}>
            Choisir
          </button>
          <button
            type="button"
            className="button"
            onClick={() => void connect(typed)}
            disabled={connecting || !folder.trim()}
          >
            Connecter
          </button>
        </div>
      </Field>
      {error && <p className="form-error">{error}</p>}
    </Section>
  );
}

/** Page of the connection, once it is there. */
export function ClaudeCodeForm({
  profile,
  onChange,
}: {
  profile: ApiProfile;
  onChange: (patch: Partial<ApiProfile>) => void;
}) {
  const configDir = profile.config_dir ?? "";
  /** Undefined while it is asked, null when Claude Code or the folder is missing. */
  const [status, setStatus] = useState<ClaudeStatus | null>();
  const [error, setError] = useState<string | null>(null);
  const check = useCallback(async () => {
    setError(null);
    try {
      setStatus(await api.claudeCodeStatus(configDir));
    } catch (cause) {
      setStatus(null);
      setError(errorMessage(cause));
    }
  }, [configDir]);
  useEffect(() => void check(), [check]);
  const [probe, setProbe] = useState<ApiProbe | null>(null);
  const [probeError, setProbeError] = useState<string | null>(null);
  const signedIn = status?.signed_in;

  useEffect(() => {
    if (!signedIn) return;
    let current = true;
    api
      .claudeCodeModels(configDir)
      .then((found) => current && setProbe(found))
      .catch((cause) => current && setProbeError(errorMessage(cause)));
    return () => {
      current = false;
    };
  }, [signedIn, configDir]);

  return (
    <Section title={profile.name}>
      {status === undefined && <p className="hint">Recherche de Claude Code</p>}
      {status === null && (
        <>
          <p className="form-error">
            {error ?? "Claude Code n'est plus sur cet ordinateur, ou a changé de place."}
          </p>
          <button type="button" className="button" onClick={() => void check()}>
            Vérifier à nouveau
          </button>
        </>
      )}
      {status && !status.signed_in && <SignIn configDir={configDir} onCheck={() => void check()} />}
      {status?.signed_in && (
        <p className="hint">
          Connecté : {status.account}, {configDir || "dossier par défaut"}.
        </p>
      )}
      <Field label="Nom" hint="Affiché dans le menu des models, pour reconnaître ce compte.">
        <input
          value={profile.name}
          maxLength={60}
          onChange={(event) => onChange({ name: event.target.value })}
        />
      </Field>
      <Field label="Model" hint="Tu peux aussi le changer sous la zone de saisie.">
        <select
          value={profile.model}
          onChange={(event) => onChange(inUse(profile, choiceOf(profile, event.target.value)))}
        >
          {[...new Set([profile.model, ...(probe?.models ?? [])])].map((model) => (
            <option key={model}>{model}</option>
          ))}
        </select>
      </Field>
      {probeError && <p className="form-error">{probeError}</p>}
      <p className="hint">
        Claude Code travaille avec ses propres tools, sa mémoire et ses réglages. Agion garde tes
        validations et la copie des fichiers avant chaque modification. Le sandbox d'Agion ne le
        contient pas : si tu l'as activé, chaque commande te demande ton accord.
      </p>
    </Section>
  );
}
