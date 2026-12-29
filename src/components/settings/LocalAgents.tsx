import { useCallback, useEffect, useState } from "react";
import type { AgentStatus, ApiProbe, ApiProfile, LocalAgent } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { told } from "../../lib/i18n";
import { PROGRAMS, choiceOf, inUse, programUrl, type Program } from "../../lib/models";
import { Field, Section } from "./fields";

/** The agents that keep each account in a folder: what names it to them, and an example. */
const FOLDERS: Partial<Record<Program, { variable: string; example: string }>> = {
  "claude-code": { variable: "CLAUDE_CONFIG_DIR", example: "~/.claude-perso" },
  codex: { variable: "CODEX_HOME", example: "~/.codex-perso" },
};

/** Name of a new connection: `~/.claude-perso` gives "Claude Code perso". */
export function accountName(program: Program, configDir: string): string {
  const folder = configDir.split(/[\\/]/).pop() ?? "";
  return [PROGRAMS[program].name, folder.replace(/^\.?(claude|codex)[-_.]*/i, "")]
    .filter(Boolean)
    .join(" ");
}

function SignIn({ program, configDir = "" }: { program: Program; configDir?: string }) {
  const { name, login } = PROGRAMS[program];
  const variable = FOLDERS[program]?.variable;
  return (
    <p className="hint">
      {name} est installé, mais pas connecté à un compte. Ouvre un terminal, lance{" "}
      <code>{configDir && variable ? `${variable}="${configDir}" ${login}` : login}</code> et
      connecte-toi, puis reviens ici.
    </p>
  );
}

/** Proposes the agents found on this computer, and their accounts. Shows nothing when there is none. */
export function AgentsOffer({
  connected,
  onConnect,
}: {
  /** The connections already there. */
  connected: ApiProfile[];
  onConnect: (program: Program, configDir: string, model: string) => void;
}) {
  const [agents, setAgents] = useState<LocalAgent[] | null>(null);
  const [folder, setFolder] = useState("");
  const [chosen, setChosen] = useState<Program | null>(null);
  const [connecting, setConnecting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const check = useCallback(async () => {
    setError(null);
    try {
      setAgents(await api.localAgents());
    } catch (cause) {
      setAgents([]);
      setError(errorMessage(cause));
    }
  }, []);
  useEffect(() => void check(), [check]);
  if (!agents || (agents.length === 0 && !error)) return null;

  const isConnected = (program: Program, configDir: string) =>
    connected.some(
      (profile) =>
        profile.base_url === programUrl(program) && (profile.config_dir ?? "") === configDir,
    );
  const connect = async (program: Program, find: () => Promise<string>) => {
    setConnecting(true);
    setError(null);
    try {
      const configDir = await find();
      onConnect(program, configDir, (await api.agentModels(program, configDir)).models[0] ?? "");
    } catch (cause) {
      setError(errorMessage(cause));
      setConnecting(false);
    }
  };
  /** The account of the folder typed, once it is one that can be used. */
  const typed = async (program: Program) => {
    const status = await api.agentStatus(program, folder);
    if (!status) throw new Error(`${PROGRAMS[program].name} n'est plus sur cet ordinateur.`);
    if (isConnected(program, status.config_dir))
      throw new Error("Ce compte est déjà dans la liste.");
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

  const offered = agents.flatMap(({ program, accounts }) =>
    accounts
      .filter((account) => account.signed_in && !isConnected(program, account.config_dir))
      .map((account) => ({ ...account, program })),
  );
  const signedOut = agents.filter(
    ({ program, accounts, error: unread }) =>
      !unread &&
      !accounts.some((account) => account.signed_in) &&
      !connected.some((profile) => profile.base_url === programUrl(program)),
  );
  const unread = agents.filter((agent) => agent.error);
  const separate = agents.map((agent) => agent.program).filter((program) => FOLDERS[program]);
  const target = chosen ?? separate[0];
  return (
    <Section
      title="Agents de cet ordinateur"
      description="Agion peut leur confier tes conversations : ils travaillent avec ton compte, sans clé à copier."
    >
      {offered.length > 0 && (
        <ul className="starter-list">
          {offered.map(({ program, config_dir, account }) => (
            <li key={`${program} ${config_dir}`} className="allow-rule">
              <span>
                {accountName(program, config_dir)}
                <span className="hint">
                  {FOLDERS[program]
                    ? `${told(account)}, ${config_dir || "dossier par défaut"}`
                    : told(account)}
                </span>
              </span>
              <button
                type="button"
                className="button"
                aria-label={`Utiliser ${accountName(program, config_dir)}`}
                onClick={() => void connect(program, async () => config_dir)}
                disabled={connecting}
              >
                {connecting ? "Connexion" : "Utiliser"}
              </button>
            </li>
          ))}
        </ul>
      )}
      {signedOut.map(({ program }) => (
        <SignIn key={program} program={program} />
      ))}
      {unread.map(({ program, error: why }) => (
        <p key={program} className="form-error">
          {PROGRAMS[program].name} : {told(why ?? "")}
        </p>
      ))}
      {(signedOut.length > 0 || unread.length > 0 || agents.length === 0) && (
        <button type="button" className="button" onClick={() => void check()}>
          Vérifier à nouveau
        </button>
      )}
      {target && (
        <Field
          label="Dossier d'un autre compte"
          hint={`Celui de ${FOLDERS[target]?.variable}, si Agion ne l'a pas trouvé.`}
        >
          <div className="field-row">
            {separate.length > 1 && (
              <select
                aria-label="Agent de ce dossier"
                value={target}
                onChange={(event) => setChosen(event.target.value as Program)}
              >
                {separate.map((program) => (
                  <option key={program} value={program}>
                    {PROGRAMS[program].name}
                  </option>
                ))}
              </select>
            )}
            <input
              value={folder}
              placeholder={FOLDERS[target]?.example}
              spellCheck={false}
              onChange={(event) => setFolder(event.target.value)}
            />
            <button type="button" className="button" onClick={() => void pick()}>
              Choisir
            </button>
            <button
              type="button"
              className="button"
              onClick={() => void connect(target, () => typed(target))}
              disabled={connecting || !folder.trim()}
            >
              Connecter
            </button>
          </div>
        </Field>
      )}
      {error && <p className="form-error">{error}</p>}
    </Section>
  );
}

/** Page of the connection, once it is there. */
export function AgentForm({
  profile,
  program,
  onChange,
}: {
  profile: ApiProfile;
  program: Program;
  onChange: (patch: Partial<ApiProfile>) => void;
}) {
  const { name } = PROGRAMS[program];
  const configDir = profile.config_dir ?? "";
  /** Undefined while it is asked, null when the agent or its folder is missing. */
  const [status, setStatus] = useState<AgentStatus | null>();
  const [error, setError] = useState<string | null>(null);
  const check = useCallback(async () => {
    setError(null);
    try {
      setStatus(await api.agentStatus(program, configDir));
    } catch (cause) {
      setStatus(null);
      setError(errorMessage(cause));
    }
  }, [program, configDir]);
  useEffect(() => void check(), [check]);
  const [probe, setProbe] = useState<ApiProbe | null>(null);
  const [probeError, setProbeError] = useState<string | null>(null);
  const signedIn = status?.signed_in;

  useEffect(() => {
    if (!signedIn) return;
    let current = true;
    api
      .agentModels(program, configDir)
      .then((found) => current && setProbe(found))
      .catch((cause) => current && setProbeError(errorMessage(cause)));
    return () => {
      current = false;
    };
  }, [signedIn, program, configDir]);

  return (
    <Section title={profile.name}>
      {status === undefined && <p className="hint">Recherche de {name}</p>}
      {status === null && (
        <>
          <p className="form-error">
            {error ?? `${name} n'est plus sur cet ordinateur, ou a changé de place.`}
          </p>
          <button type="button" className="button" onClick={() => void check()}>
            Vérifier à nouveau
          </button>
        </>
      )}
      {status && !status.signed_in && (
        <>
          <SignIn program={program} configDir={configDir} />
          <button type="button" className="button" onClick={() => void check()}>
            Vérifier à nouveau
          </button>
        </>
      )}
      {status?.signed_in && (
        <p className="hint">
          Connecté : {told(status.account)}
          {FOLDERS[program] && `, ${configDir || "dossier par défaut"}`}.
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
        {name} travaille avec ses propres tools, sa mémoire et ses réglages. Agion garde tes
        validations et la copie des fichiers avant chaque modification. Le sandbox d'Agion ne le
        contient pas. Sur macOS, Claude Code et Codex ont le leur, à activer dans Dossiers et
        autorisations.
      </p>
    </Section>
  );
}
