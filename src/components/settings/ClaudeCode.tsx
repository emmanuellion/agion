import { useCallback, useEffect, useState } from "react";
import type { ApiProbe, ApiProfile, ClaudeStatus } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { choiceOf, inUse } from "../../lib/models";
import { Field, Section } from "./fields";

/** Claude Code as this computer has it: undefined while it is asked, null when it is missing. */
function useClaudeCode() {
  const [status, setStatus] = useState<ClaudeStatus | null>();
  const [error, setError] = useState<string | null>(null);
  const check = useCallback(async () => {
    setError(null);
    try {
      setStatus(await api.claudeCodeStatus());
    } catch (cause) {
      setStatus(null);
      setError(errorMessage(cause));
    }
  }, []);
  useEffect(() => void check(), [check]);
  return { status, error, check };
}

function SignIn({ onCheck }: { onCheck: () => void }) {
  return (
    <>
      <p className="hint">
        Claude Code est installé, mais pas connecté à un compte. Ouvre un terminal, lance{" "}
        <code>claude</code> et connecte-toi, puis reviens ici.
      </p>
      <button type="button" className="button" onClick={onCheck}>
        Vérifier à nouveau
      </button>
    </>
  );
}

/** Proposes the Claude Code found on this computer. Shows nothing when there is none. */
export function ClaudeCodeOffer({ onConnect }: { onConnect: (model: string) => void }) {
  const { status, check } = useClaudeCode();
  const [connecting, setConnecting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  if (!status) return null;

  const connect = async () => {
    setConnecting(true);
    setError(null);
    try {
      onConnect((await api.claudeCodeModels()).models[0]);
    } catch (cause) {
      setError(errorMessage(cause));
      setConnecting(false);
    }
  };

  return (
    <Section title="Claude Code est sur cet ordinateur">
      {status.signed_in ? (
        <>
          <p className="hint">
            Il est connecté ({status.account}). Agion peut lui confier tes conversations : il
            travaille avec ton compte, sans clé à copier.
          </p>
          <button
            type="button"
            className="button"
            onClick={() => void connect()}
            disabled={connecting}
          >
            {connecting ? "Connexion" : "Utiliser Claude Code dans Agion"}
          </button>
          {error && <p className="form-error">{error}</p>}
        </>
      ) : (
        <SignIn onCheck={() => void check()} />
      )}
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
  const { status, error, check } = useClaudeCode();
  const [probe, setProbe] = useState<ApiProbe | null>(null);
  const [probeError, setProbeError] = useState<string | null>(null);
  const signedIn = status?.signed_in;

  useEffect(() => {
    if (!signedIn) return;
    let current = true;
    api
      .claudeCodeModels()
      .then((found) => current && setProbe(found))
      .catch((cause) => current && setProbeError(errorMessage(cause)));
    return () => {
      current = false;
    };
  }, [signedIn]);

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
      {status && !status.signed_in && <SignIn onCheck={() => void check()} />}
      {status?.signed_in && <p className="hint">Connecté : {status.account}.</p>}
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
