import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { ApiProfile, Config, LocalAgent, ModelCandidate } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { cn, formatBytes } from "../../lib/format";
import { told } from "../../lib/i18n";
import { PROGRAMS, choiceOf, inUse, programUrl, type Program } from "../../lib/models";
import { BLANK, BLANK_PROVIDER, PRESETS, host, incomplete } from "../../lib/services";
import { accountName } from "../settings/LocalAgents";
import { Dialog } from "../ui/Dialog";

interface Props {
  config: Config;
  models: ModelCandidate[];
  /** Works with a file of this computer. */
  onUseFile: (modelPath: string, workspace: string) => Promise<void>;
  /** Works with a connection: an agent of this computer, or an API. */
  onUseProfile: (profile: ApiProfile, workspace: string) => Promise<void>;
  onDismiss: () => void;
  onUseApi: () => void;
}

type Way =
  | { id: string; kind: "agent"; program: Program; configDir: string; name: string; meta: string }
  | { id: string; kind: "file"; path: string; name: string; meta: string }
  | { id: "key"; kind: "key"; name: string; meta: string }
  | { id: "download"; kind: "download"; name: string; meta: string };

/** The services a key alone opens. The others ask for more: the settings do. */
const SERVICES = PRESETS.filter((service) => service.keys && !incomplete(service.base_url));

/** What starts the most common keys. The others are picked by hand. */
const PREFIXES: [RegExp, string][] = [
  [/^sk-ant-/, "Anthropic"],
  [/^sk-or-/, "OpenRouter"],
  [/^sk-(proj|svcacct)-/, "OpenAI"],
  [/^xai-/, "xAI (Grok)"],
  [/^hf_/, "Hugging Face"],
  [/^fw_/, "Fireworks"],
];

const newId = () => `api-${Date.now().toString(36)}`;

/** First launch: who answers, and the folder the agent starts in. */
export function Onboarding({
  config,
  models,
  onUseFile,
  onUseProfile,
  onDismiss,
  onUseApi,
}: Props) {
  /** Null while the agents of this computer are looked for. */
  const [agents, setAgents] = useState<LocalAgent[] | null>(null);
  const [starter, setStarter] = useState<{ name: string; size: number } | null>(null);
  const [file, setFile] = useState<string | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [workspace, setWorkspace] = useState(config.agent.workspace);
  const [service, setService] = useState(SERVICES[0].name);
  const [key, setKey] = useState("");
  /** The connection a key opened, and its models to pick from. */
  const [opened, setOpened] = useState<{ profile: ApiProfile; models: string[] } | null>(null);
  const [busy, setBusy] = useState(false);
  /** Bytes received of the download under way. */
  const [received, setReceived] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api.localAgents().then(setAgents, () => setAgents([]));
    api.starterModel().then(setStarter, () => undefined);
  }, []);

  const downloading = useRef(false);
  useEffect(() => {
    const subscription = listen<number>("agion://starter", (event) => {
      if (downloading.current) setReceived(event.payload);
    });
    return () => {
      void subscription.then((unlisten) => unlisten());
      // Put off: nothing goes on loading behind the user's back.
      if (downloading.current) void api.cancelStarterModel();
    };
  }, []);

  const files = [
    ...(file ? [{ path: file, name: file.split(/[\\/]/).pop() ?? file, meta: "" }] : []),
    ...models
      .filter((model) => model.path !== file)
      .slice(0, 3)
      .map(({ path, name, size, source }) => ({
        path,
        name,
        meta: `${formatBytes(size)}, ${told(source)}`,
      })),
  ];
  const ways: Way[] = [
    ...(agents ?? []).flatMap(({ program, accounts }) =>
      accounts
        .filter((account) => account.signed_in)
        .map(({ config_dir, account }): Way => ({
          id: `${program} ${config_dir}`,
          kind: "agent",
          program,
          configDir: config_dir,
          name: accountName(program, config_dir),
          meta: told(account),
        })),
    ),
    ...files.map((found): Way => ({ id: found.path, kind: "file", ...found })),
    { id: "key", kind: "key", name: "Une API key", meta: "DeepSeek, OpenAI, Anthropic, Mistral…" },
    ...(starter
      ? [
          {
            id: "download",
            kind: "download",
            name: `Télécharger ${starter.name}`,
            meta: `${formatBytes(starter.size)}, gratuit, reste sur cet ordinateur`,
          } satisfies Way,
        ]
      : []),
  ];
  const way = ways.find((item) => item.id === picked) ?? ways[0];
  const signedOut = (agents ?? []).filter(
    ({ accounts, error: unread }) => !unread && !accounts.some((account) => account.signed_in),
  );
  const preset = SERVICES.find((item) => item.name === service) ?? SERVICES[0];

  const attempt = async (work: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (cause) {
      setError(errorMessage(cause));
    } finally {
      setBusy(false);
    }
  };

  /** Asks the service for its models: the key is right when it answers. */
  const openKey = async () => {
    const { keys: _, optional: __, reseller, ...fields } = preset;
    const profile: ApiProfile = {
      ...(reseller ? BLANK_PROVIDER : BLANK),
      ...fields,
      id: newId(),
      api_key: key.trim(),
    };
    const probe = await api.testApiConnection(profile);
    const model = profile.model || probe.models[0] || "";
    setOpened({
      profile: { ...profile, ...inUse(profile, choiceOf(profile, model, probe)) },
      models: [...new Set([model, ...probe.models])].filter(Boolean),
    });
  };

  const download = async () => {
    downloading.current = true;
    setReceived(0);
    try {
      const path = await api.installStarterModel();
      downloading.current = false;
      await onUseFile(path, workspace.trim());
    } finally {
      downloading.current = false;
      setReceived(null);
    }
  };

  const start = () =>
    attempt(async () => {
      if (way.kind === "file") return onUseFile(way.path, workspace.trim());
      if (way.kind === "download") return download();
      if (way.kind === "key") {
        return opened ? onUseProfile(opened.profile, workspace.trim()) : openKey();
      }
      const { models: known } = await api.agentModels(way.program, way.configDir);
      return onUseProfile(
        {
          ...BLANK_PROVIDER,
          id: newId(),
          name: way.name,
          base_url: programUrl(way.program),
          config_dir: way.configDir,
          model: known[0] ?? "",
          context_window: 200_000,
        },
        workspace.trim(),
      );
    });

  const browse = async (directory: boolean, apply: (path: string) => void) => {
    try {
      const path = directory ? await api.pickFolder() : (await api.pickFile(["gguf"], false))[0];
      if (path) apply(path);
    } catch (cause) {
      setError(errorMessage(cause));
    }
  };

  const action = () => {
    if (received !== null) return "Téléchargement";
    if (busy) return "Connexion";
    if (way.kind === "agent") return `Utiliser ${way.name}`;
    if (way.kind === "file") return "Démarrer ce model";
    if (way.kind === "download") return "Télécharger et démarrer";
    return opened ? "Commencer" : "Vérifier la clé";
  };

  return (
    <Dialog label="Configuration d'Agion" onClose={onDismiss} className="onboarding">
      <h1>Avec quoi Agion doit-il travailler ?</h1>
      <p className="onboarding__lead">Tu pourras en changer à tout moment sous la zone de texte.</p>

      <fieldset className="ways" aria-label="Le model" disabled={busy}>
        {ways.map((item) => (
          <label key={item.id} className={cn("way", item.id === way.id && "is-selected")}>
            <input
              type="radio"
              name="way"
              checked={item.id === way.id}
              onChange={() => {
                setPicked(item.id);
                setError(null);
              }}
            />
            <span className="way__name">{item.name}</span>
            <span className="way__meta">{item.meta}</span>
          </label>
        ))}
      </fieldset>

      {way.kind === "key" && (
        <div className="onboarding__key">
          <label className="field">
            <span className="field__label">Service</span>
            <select
              value={service}
              disabled={busy}
              onChange={(event) => {
                setService(event.target.value);
                setOpened(null);
              }}
            >
              {SERVICES.map((item) => (
                <option key={item.name}>{item.name}</option>
              ))}
            </select>
          </label>
          <label className="field">
            <span className="field__label">API key</span>
            <input
              type="password"
              value={key}
              disabled={busy}
              autoComplete="off"
              onChange={(event) => {
                const typed = event.target.value;
                setKey(typed);
                setOpened(null);
                const known = PREFIXES.find(([prefix]) => prefix.test(typed.trim()));
                if (known) setService(known[1]);
              }}
            />
          </label>
          {opened && (
            <label className="field field--wide">
              <span className="field__label">Model</span>
              <select
                value={opened.profile.model}
                disabled={busy}
                onChange={(event) => {
                  const model = event.target.value;
                  void attempt(async () => {
                    const { profile } = opened;
                    const probe = await api.testApiConnection(profile);
                    setOpened({
                      ...opened,
                      profile: { ...profile, ...inUse(profile, choiceOf(profile, model, probe)) },
                    });
                  });
                }}
              >
                {opened.models.map((model) => (
                  <option key={model}>{model}</option>
                ))}
              </select>
            </label>
          )}
          <p className="hint field--wide">
            <button type="button" className="link" onClick={() => void openUrl(preset.keys!)}>
              Créer une clé sur {host(preset.keys!)}
            </button>
            {" ou "}
            <button type="button" className="link" onClick={onUseApi}>
              configurer un autre service
            </button>
            .
          </p>
        </div>
      )}

      {received !== null && starter && (
        <div className="onboarding__progress">
          <progress value={received} max={starter.size} aria-label="Téléchargement du model" />
          <p className="hint">
            {formatBytes(received)} sur {formatBytes(starter.size)}
          </p>
        </div>
      )}

      {agents === null && <p className="hint">Recherche des agents de cet ordinateur</p>}
      {signedOut.map(({ program }) => (
        <p key={program} className="hint">
          {PROGRAMS[program].name} est installé, mais pas connecté : lance{" "}
          <code>{PROGRAMS[program].login}</code> dans un terminal pour l'utiliser ici.
        </p>
      ))}
      <p className="hint">
        <button
          type="button"
          className="link"
          disabled={busy}
          onClick={() =>
            void browse(false, (path) => {
              setFile(path);
              setPicked(path);
            })
          }
        >
          Choisir un fichier .gguf
        </button>
      </p>

      <section>
        <h2>Le workspace</h2>
        <p className="hint">
          Le dossier où l'agent commence. Il peut lire ailleurs sur cet ordinateur, mais demande ton
          accord avant d'y modifier un fichier.
        </p>
        <div className="field-row">
          <input
            value={workspace}
            aria-label="Workspace"
            disabled={busy}
            onChange={(event) => setWorkspace(event.target.value)}
          />
          <button
            type="button"
            className="button"
            disabled={busy}
            onClick={() => void browse(true, setWorkspace)}
          >
            Choisir
          </button>
        </div>
      </section>

      {error && (
        <div className="notice notice--error" role="alert">
          {told(error)}
        </div>
      )}

      <div className="dialog__actions">
        <button
          type="button"
          className="button"
          onClick={() => {
            if (received === null) onDismiss();
            else void api.cancelStarterModel();
          }}
        >
          {received === null ? "Plus tard" : "Annuler le téléchargement"}
        </button>
        <button
          type="button"
          className="button button--primary"
          onClick={() => void start()}
          disabled={busy || !workspace.trim() || (way.kind === "key" && !key.trim())}
        >
          {action()}
        </button>
      </div>
    </Dialog>
  );
}
