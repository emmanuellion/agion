import { openUrl } from "@tauri-apps/plugin-opener";
import type { McpAuth, McpAuthStatus, McpServer, McpTool } from "../../lib/types";
import { Field, Toggle } from "./fields";
import { presetOf, type McpPreset } from "./mcpPresets";

/** Splits a command line on spaces, keeping "quoted parts" together. */
export function splitCommand(line: string): string[] {
  return [...line.matchAll(/"([^"]*)"|(\S+)/g)].map((match) => match[1] ?? match[2]);
}

export function joinCommand(server: McpServer): string {
  return [server.command, ...server.args]
    .filter((part, index) => index > 0 || part)
    .map((part) => (/\s/.test(part) || part === "" ? `"${part}"` : part))
    .join(" ");
}

/** "KEY=value" lines (environment) or "Name: value" lines (headers). */
export function pairsText(pairs: Record<string, string>, separator: string): string {
  return Object.entries(pairs)
    .map(([key, value]) => `${key}${separator}${value}`)
    .join("\n");
}

export function parsePairs(text: string, separator: string): Record<string, string> {
  const pairs: Record<string, string> = {};
  for (const line of text.split("\n")) {
    const at = line.indexOf(separator);
    if (at > 0) pairs[line.slice(0, at).trim()] = line.slice(at + 1).trim();
  }
  return pairs;
}

export const isHttp = (server: McpServer) => server.transport === "http";

/** Same authorization server and client: one sign-in serves them all, as in mcp_oauth.rs. */
const signInKey = (server: McpServer) =>
  server.auth?.issuer && server.auth.client_id
    ? `${server.auth.issuer}|${server.auth.client_id}`
    : null;

/** The servers one sign-in serves along with `current`, `current` included. */
export function sharingOf(servers: McpServer[], current: McpServer): McpServer[] {
  const key = signInKey(current);
  return key ? servers.filter((server) => signInKey(server) === key) : [current];
}

export type Probe = { tools: McpTool[] } | { error: string } | "running";
export type SignIn = { busy: boolean; error?: string };

type Change = (patch: Partial<McpServer>) => void;
type ChangeAuth = (patch: Partial<McpAuth>) => void;

interface FormProps {
  server: McpServer;
  servers: McpServer[];
  index: number;
  expert: boolean;
  status: McpAuthStatus | undefined;
  signIn: SignIn;
  probe: Probe | null;
  change: Change;
  changeAuth: ChangeAuth;
  onConnect: () => void;
  onDisconnect: () => void;
  onTest: () => void;
}

export function McpServerForm(props: FormProps) {
  const { server, servers, index, expert, change, changeAuth } = props;
  const duplicate = servers.some((other, i) => i !== index && other.name === server.name);
  const preset = presetOf(server);
  // Presets fix the transport and the kind of sign-in; custom servers choose.
  const custom = !preset || preset.id.startsWith("custom");
  return (
    <div className="mcp-form">
      {preset && <PresetHint preset={preset} />}
      <div className="grid">
        <Field
          label="Nom"
          hint={duplicate ? "Ce nom est déjà pris." : "Court : il préfixe le nom des outils."}
        >
          <input
            value={server.name}
            spellCheck={false}
            aria-invalid={duplicate}
            onChange={(event) => change({ name: event.target.value.trim() })}
          />
        </Field>
        {custom && (
          <Field label="Type">
            <select
              value={isHttp(server) ? "http" : "stdio"}
              onChange={(event) => change({ transport: event.target.value })}
            >
              <option value="stdio">Commande locale</option>
              <option value="http">Adresse web</option>
            </select>
          </Field>
        )}
        {isHttp(server) ? (
          <HttpFields
            server={server}
            custom={custom}
            expert={expert}
            change={change}
            changeAuth={changeAuth}
          />
        ) : (
          <StdioFields server={server} change={change} />
        )}
      </div>

      {isHttp(server) && server.auth.kind === "oauth" && (
        <SignInRow
          server={server}
          servers={servers}
          custom={custom}
          status={props.status}
          signIn={props.signIn}
          onConnect={props.onConnect}
          onDisconnect={props.onDisconnect}
        />
      )}

      <Toggle
        checked={server.enabled}
        onChange={(enabled) => change({ enabled })}
        label="Proposer ses outils au modèle"
      />
      <ProbeRow server={server} probe={props.probe} onTest={props.onTest} />
    </div>
  );
}

function PresetHint({ preset }: { preset: McpPreset }) {
  return (
    <p className="hint">
      {preset.help}{" "}
      {preset.link && (
        <button type="button" className="link" onClick={() => void openUrl(preset.link!.url)}>
          {preset.link.label}
        </button>
      )}
    </p>
  );
}

function StdioFields({ server, change }: { server: McpServer; change: Change }) {
  return (
    <>
      <Field
        label="Commande"
        hint="Avec ses arguments, comme dans un terminal. Entoure de guillemets un chemin qui contient des espaces."
        wide
      >
        <input
          defaultValue={joinCommand(server)}
          placeholder="npx -y @modelcontextprotocol/server-filesystem C:\Users\moi\Documents"
          spellCheck={false}
          onChange={(event) => {
            const [command = "", ...args] = splitCommand(event.target.value);
            change({ command, args });
          }}
        />
      </Field>
      <Field label="Variables d'environnement" hint="Une par ligne : NOM=valeur." wide>
        <textarea
          rows={2}
          defaultValue={pairsText(server.env, "=")}
          placeholder="API_TOKEN=..."
          spellCheck={false}
          onChange={(event) => change({ env: parsePairs(event.target.value, "=") })}
        />
      </Field>
    </>
  );
}

interface AuthProps {
  server: McpServer;
  custom: boolean;
  expert: boolean;
  change: Change;
  changeAuth: ChangeAuth;
}

function HttpFields({ server, custom, expert, change, changeAuth }: AuthProps) {
  return (
    <>
      <Field label="Adresse" wide>
        <input
          value={server.url}
          placeholder="https://exemple.com/mcp"
          spellCheck={false}
          onChange={(event) => change({ url: event.target.value.trim() })}
        />
      </Field>
      {custom && (
        <Field label="Connexion">
          <select
            value={server.auth.kind || "none"}
            onChange={(event) => changeAuth({ kind: event.target.value })}
          >
            <option value="none">Aucune</option>
            <option value="bearer">{"Jeton d'accès"}</option>
            <option value="oauth">Se connecter (OAuth)</option>
          </select>
        </Field>
      )}
      {server.auth.kind === "bearer" && (
        <Field label="Jeton d'accès" hint="Envoyé dans l'en-tête Authorization." wide>
          <input
            type="password"
            value={server.auth.token}
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => changeAuth({ token: event.target.value.trim() })}
          />
        </Field>
      )}
      {server.auth.kind === "oauth" && (
        <OAuthFields
          server={server}
          custom={custom}
          expert={expert}
          change={change}
          changeAuth={changeAuth}
        />
      )}
      {expert && (
        <Field label="En-têtes HTTP" hint="Un par ligne : Nom: valeur." wide>
          <textarea
            rows={2}
            defaultValue={pairsText(server.headers, ": ")}
            placeholder="X-MCP-Toolsets: repos,issues"
            spellCheck={false}
            onChange={(event) => change({ headers: parsePairs(event.target.value, ":") })}
          />
        </Field>
      )}
    </>
  );
}

function OAuthFields({ server, custom, expert, changeAuth }: AuthProps) {
  return (
    <>
      <Field
        label="ID client OAuth"
        hint={custom ? "Facultatif si le service l'attribue automatiquement." : undefined}
      >
        <input
          value={server.auth.client_id}
          spellCheck={false}
          onChange={(event) => changeAuth({ client_id: event.target.value.trim() })}
        />
      </Field>
      <Field label="Secret client">
        <input
          type="password"
          value={server.auth.client_secret}
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => changeAuth({ client_secret: event.target.value.trim() })}
        />
      </Field>
      {(custom || expert) && (
        <Field
          label="Autorisations demandées"
          hint="Une par ligne (scopes OAuth). Vide : celles du service."
          wide
        >
          <textarea
            rows={2}
            defaultValue={server.auth.scopes.join("\n")}
            spellCheck={false}
            onChange={(event) =>
              changeAuth({
                scopes: event.target.value
                  .split("\n")
                  .map((line) => line.trim())
                  .filter(Boolean),
              })
            }
          />
        </Field>
      )}
      {expert && (
        <Field
          label="Serveur d'autorisation"
          hint="Vide : trouvé à partir de l'adresse du serveur."
          wide
        >
          <input
            value={server.auth.issuer}
            placeholder="https://accounts.google.com"
            spellCheck={false}
            onChange={(event) => changeAuth({ issuer: event.target.value.trim() })}
          />
        </Field>
      )}
    </>
  );
}

interface SignInProps {
  server: McpServer;
  servers: McpServer[];
  custom: boolean;
  status: McpAuthStatus | undefined;
  signIn: SignIn;
  onConnect: () => void;
  onDisconnect: () => void;
}

function SignInRow({
  server,
  servers,
  custom,
  status,
  signIn,
  onConnect,
  onDisconnect,
}: SignInProps) {
  const sharing = sharingOf(servers, server);
  const together =
    sharing.length > 1 ? ` pour ${sharing.map((other) => other.name).join(", ")}` : "";
  const google = server.auth?.issuer === "https://accounts.google.com";
  return (
    <div className="row">
      {status?.connected ? (
        <>
          <span className="row__ok" role="status">
            Connecté
            {google ? " à Google" : ""}
            {together}
            {status.renewable ? ", renouvelé automatiquement" : ""}
          </span>
          <button type="button" className="button" onClick={onConnect} disabled={signIn.busy}>
            Se reconnecter
          </button>
          <button type="button" className="button button--quiet-danger" onClick={onDisconnect}>
            Se déconnecter
          </button>
        </>
      ) : (
        <>
          <button
            type="button"
            className="button button--primary"
            onClick={onConnect}
            disabled={signIn.busy || !server.url || (!custom && !server.auth.client_id)}
          >
            {signIn.busy
              ? "Termine la connexion dans le navigateur"
              : google
                ? "Se connecter à Google"
                : "Se connecter"}
          </button>
          {together && <span className="hint">Une seule connexion{together}</span>}
        </>
      )}
      {signIn.error && (
        <span className="form-error" role="alert">
          {signIn.error}
        </span>
      )}
    </div>
  );
}

function ProbeRow({
  server,
  probe,
  onTest,
}: {
  server: McpServer;
  probe: Probe | null;
  onTest: () => void;
}) {
  const ready = isHttp(server) ? Boolean(server.url) : Boolean(server.command);
  return (
    <div className="row">
      <button
        type="button"
        className="button"
        onClick={onTest}
        disabled={!ready || probe === "running"}
      >
        {probe === "running" ? "Connexion au serveur" : "Tester"}
      </button>
      {probe && probe !== "running" && "error" in probe && (
        <span className="form-error" role="alert">
          {probe.error}
        </span>
      )}
      {probe && probe !== "running" && "tools" in probe && (
        <span className="row__ok" role="status">
          {probe.tools.length} outil{probe.tools.length > 1 ? "s" : ""} :{" "}
          {probe.tools.map((tool) => tool.tool).join(", ") || "aucun"}
        </span>
      )}
    </div>
  );
}
