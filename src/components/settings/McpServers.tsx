import { useEffect, useRef, useState } from "react";
import { ChevronRight, Plus, Trash2 } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { McpAuth, McpAuthStatus, McpServer, McpTool } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { cn } from "../../lib/format";
import { Field, Section, Toggle, patchTools, type TabProps } from "./fields";
import { MCP_PRESETS, fromPreset, presetOf } from "./mcpPresets";

/** Splits a command line on spaces, keeping "quoted parts" together. */
export function splitCommand(line: string): string[] {
  return [...line.matchAll(/"([^"]*)"|(\S+)/g)].map((match) => match[1] ?? match[2]);
}

function joinCommand(server: McpServer): string {
  return [server.command, ...server.args]
    .filter((part, index) => index > 0 || part)
    .map((part) => (/\s/.test(part) || part === "" ? `"${part}"` : part))
    .join(" ");
}

/** "KEY=value" lines (environment) or "Name: value" lines (headers). */
function pairsText(pairs: Record<string, string>, separator: string): string {
  return Object.entries(pairs)
    .map(([key, value]) => `${key}${separator}${value}`)
    .join("\n");
}

function parsePairs(text: string, separator: string): Record<string, string> {
  const pairs: Record<string, string> = {};
  for (const line of text.split("\n")) {
    const at = line.indexOf(separator);
    if (at > 0) pairs[line.slice(0, at).trim()] = line.slice(at + 1).trim();
  }
  return pairs;
}

const isHttp = (server: McpServer) => server.transport === "http";

/** Same authorization server and client: one sign-in serves them all, as in mcp_oauth.rs. */
const signInKey = (server: McpServer) =>
  server.auth?.issuer && server.auth.client_id ? `${server.auth.issuer}|${server.auth.client_id}` : null;

function host(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

function describe(server: McpServer, status: McpAuthStatus | undefined): { text: string; incomplete: boolean } {
  const off = server.enabled ? "" : "Désactivé, ";
  if (isHttp(server)) {
    if (!server.url) return { text: "Adresse à saisir", incomplete: true };
    if (server.auth.kind === "bearer" && !server.auth.token) return { text: `${off}jeton à saisir`, incomplete: true };
    if (server.auth.kind === "oauth" && !status?.connected) {
      return { text: `${off}${host(server.url)}, connexion requise`, incomplete: true };
    }
    return { text: `${off}${host(server.url)}${server.auth.kind === "oauth" ? ", connecté" : ""}`, incomplete: false };
  }
  if (!server.command) return { text: "Commande à saisir", incomplete: true };
  return { text: `${off}${joinCommand(server)}`, incomplete: false };
}

type Probe = { tools: McpTool[] } | { error: string } | "running";

export function McpServers({ draft, update, expert }: TabProps) {
  const servers = draft.tools.mcp_servers;
  const [open, setOpen] = useState<number | null>(null);
  const [picking, setPicking] = useState(false);
  const [probe, setProbe] = useState<Probe | null>(null);
  const [statuses, setStatuses] = useState<Record<string, McpAuthStatus>>({});
  const [signIn, setSignIn] = useState<{ busy: boolean; error?: string }>({ busy: false });
  // Bumped on every change: a test answering late must not land under another server.
  const attempt = useRef(0);
  const resetProbe = () => {
    attempt.current += 1;
    setProbe(null);
  };
  const shown = open !== null && open < servers.length ? open : null;
  const current = shown !== null ? servers[shown] : null;

  const signature = servers.map((server) => `${server.name}|${server.url}`).join("\n");
  const refreshStatuses = () =>
    api
      .mcpAuthStatus(servers)
      .then(setStatuses)
      .catch(() => undefined);
  useEffect(() => {
    void refreshStatuses();
    // Only names and addresses change who is signed in.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [signature]);

  const save = (list: McpServer[]) => patchTools(update, { mcp_servers: list });
  const change = (patch: Partial<McpServer>) => {
    if (shown === null) return;
    save(servers.map((server, index) => (index === shown ? { ...server, ...patch } : server)));
    resetProbe();
  };
  const changeAuth = (patch: Partial<McpAuth>) => current && change({ auth: { ...current.auth, ...patch } });
  const add = (presetId: string) => {
    const preset = MCP_PRESETS.find((item) => item.id === presetId);
    if (!preset) return;
    save([...servers, fromPreset(preset, servers)]);
    setOpen(servers.length);
    setPicking(false);
    setSignIn({ busy: false });
    resetProbe();
  };
  const remove = (index: number) => {
    save(servers.filter((_, i) => i !== index));
    setOpen(null);
    resetProbe();
  };
  const test = async () => {
    if (!current) return;
    const mine = ++attempt.current;
    setProbe("running");
    let result: Probe;
    try {
      result = { tools: await api.mcpListTools(current) };
    } catch (cause) {
      result = { error: errorMessage(cause) };
    }
    if (attempt.current === mine) setProbe(result);
  };
  const connect = async () => {
    if (!current) return;
    setSignIn({ busy: true });
    try {
      // The shared sign-in asks for what every service sharing it needs.
      const scopes = [...new Set(sharing.flatMap((server) => server.auth.scopes))];
      await api.mcpConnect({ ...current, auth: { ...current.auth, scopes } });
      setSignIn({ busy: false });
    } catch (cause) {
      setSignIn({ busy: false, error: errorMessage(cause) });
    }
    void refreshStatuses();
  };
  const disconnect = async () => {
    if (!current) return;
    await api.mcpDisconnect(current.name).catch(() => undefined);
    void refreshStatuses();
  };

  const duplicate =
    current !== null && servers.some((server, index) => index !== shown && server.name === current.name);
  const preset = current ? presetOf(current) : undefined;
  // Presets fix the transport and the kind of sign-in; custom servers choose.
  const custom = !preset || preset.id.startsWith("custom");
  const status = current ? statuses[current.name] : undefined;
  const key = current ? signInKey(current) : null;
  const sharing = current ? (key ? servers.filter((server) => signInKey(server) === key) : [current]) : [];
  const together = sharing.length > 1 ? ` pour ${sharing.map((server) => server.name).join(", ")}` : "";
  const google = current?.auth?.issuer === "https://accounts.google.com";
  const ready = current
    ? isHttp(current)
      ? Boolean(current.url)
      : Boolean(current.command)
    : false;

  return (
    <Section
      title="Serveurs MCP"
      description="Branche des services externes (GitHub, Gmail, Drive, Agenda…) ou tes propres serveurs MCP. Chaque outil alourdit chaque requête : avec un petit modèle, garde-en peu d'actifs."
    >
      <ul className="connections">
        {servers.map((server, index) => {
          const meta = describe(server, statuses[server.name]);
          return (
            <li key={index} className={cn("connection", index === shown && "is-open")}>
              <button
                type="button"
                className="connection__main"
                onClick={() => {
                  setOpen(index);
                  setPicking(false);
                  setSignIn({ busy: false });
                  resetProbe();
                }}
                aria-current={index === shown}
              >
                <span className="connection__name">{server.name || "Sans nom"}</span>
                <span className={cn("connection__meta", meta.incomplete && "is-incomplete")}>{meta.text}</span>
              </button>
              <button
                type="button"
                className="icon-button connection__remove"
                aria-label={`Supprimer ${server.name}`}
                title="Supprimer"
                onClick={() => remove(index)}
              >
                <Trash2 size={15} aria-hidden />
              </button>
              <ChevronRight size={15} className="connection__chevron" aria-hidden />
            </li>
          );
        })}
        <li>
          <button
            type="button"
            className="connection__add"
            onClick={() => setPicking((value) => !value)}
            aria-expanded={picking}
          >
            <Plus size={15} aria-hidden />
            Ajouter un serveur MCP
          </button>
        </li>
      </ul>

      {picking && (
        <ul className="choices" aria-label="Serveurs MCP proposés">
          {MCP_PRESETS.map((item) => (
            <li key={item.id}>
              <button type="button" className="choice" onClick={() => add(item.id)}>
                <span className="choice__name">{item.label}</span>
                <span className="choice__meta">{item.description}</span>
              </button>
            </li>
          ))}
        </ul>
      )}

      {current && (
        <div className="mcp-form" key={shown}>
          {preset && (
            <p className="hint">
              {preset.help}{" "}
              {preset.link && (
                <button type="button" className="link" onClick={() => void openUrl(preset.link!.url)}>
                  {preset.link.label}
                </button>
              )}
            </p>
          )}
          <div className="grid">
            <Field
              label="Nom"
              hint={duplicate ? "Ce nom est déjà pris." : "Court : il préfixe le nom des outils."}
            >
              <input
                value={current.name}
                spellCheck={false}
                aria-invalid={duplicate}
                onChange={(event) => change({ name: event.target.value.trim() })}
              />
            </Field>
            {custom && (
              <Field label="Type">
                <select
                  value={isHttp(current) ? "http" : "stdio"}
                  onChange={(event) => change({ transport: event.target.value })}
                >
                  <option value="stdio">Commande locale</option>
                  <option value="http">Adresse web</option>
                </select>
              </Field>
            )}

            {!isHttp(current) && (
              <>
                <Field
                  label="Commande"
                  hint="Avec ses arguments, comme dans un terminal. Entoure de guillemets un chemin qui contient des espaces."
                  wide
                >
                  <input
                    defaultValue={joinCommand(current)}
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
                    defaultValue={pairsText(current.env, "=")}
                    placeholder="API_TOKEN=..."
                    spellCheck={false}
                    onChange={(event) => change({ env: parsePairs(event.target.value, "=") })}
                  />
                </Field>
              </>
            )}

            {isHttp(current) && (
              <>
                <Field label="Adresse" wide>
                  <input
                    value={current.url}
                    placeholder="https://exemple.com/mcp"
                    spellCheck={false}
                    onChange={(event) => change({ url: event.target.value.trim() })}
                  />
                </Field>
                {custom && (
                  <Field label="Connexion">
                    <select value={current.auth.kind || "none"} onChange={(event) => changeAuth({ kind: event.target.value })}>
                      <option value="none">Aucune</option>
                      <option value="bearer">Jeton d'accès</option>
                      <option value="oauth">Se connecter (OAuth)</option>
                    </select>
                  </Field>
                )}
                {current.auth.kind === "bearer" && (
                  <Field label="Jeton d'accès" hint="Envoyé dans l'en-tête Authorization." wide>
                    <input
                      type="password"
                      value={current.auth.token}
                      autoComplete="off"
                      spellCheck={false}
                      onChange={(event) => changeAuth({ token: event.target.value.trim() })}
                    />
                  </Field>
                )}
                {current.auth.kind === "oauth" && (
                  <>
                    <Field
                      label="ID client OAuth"
                      hint={custom ? "Facultatif si le service l'attribue automatiquement." : undefined}
                    >
                      <input
                        value={current.auth.client_id}
                        spellCheck={false}
                        onChange={(event) => changeAuth({ client_id: event.target.value.trim() })}
                      />
                    </Field>
                    <Field label="Secret client">
                      <input
                        type="password"
                        value={current.auth.client_secret}
                        autoComplete="off"
                        spellCheck={false}
                        onChange={(event) => changeAuth({ client_secret: event.target.value.trim() })}
                      />
                    </Field>
                    {(custom || expert) && (
                      <Field label="Autorisations demandées" hint="Une par ligne (scopes OAuth). Vide : celles du service." wide>
                        <textarea
                          rows={2}
                          defaultValue={current.auth.scopes.join("\n")}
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
                      <Field label="Serveur d'autorisation" hint="Vide : trouvé à partir de l'adresse du serveur." wide>
                        <input
                          value={current.auth.issuer}
                          placeholder="https://accounts.google.com"
                          spellCheck={false}
                          onChange={(event) => changeAuth({ issuer: event.target.value.trim() })}
                        />
                      </Field>
                    )}
                  </>
                )}
                {expert && (
                  <Field label="En-têtes HTTP" hint="Un par ligne : Nom: valeur." wide>
                    <textarea
                      rows={2}
                      defaultValue={pairsText(current.headers, ": ")}
                      placeholder="X-MCP-Toolsets: repos,issues"
                      spellCheck={false}
                      onChange={(event) => change({ headers: parsePairs(event.target.value, ":") })}
                    />
                  </Field>
                )}
              </>
            )}
          </div>

          {isHttp(current) && current.auth.kind === "oauth" && (
            <div className="row">
              {status?.connected ? (
                <>
                  <span className="row__ok" role="status">
                    Connecté
                    {google ? " à Google" : ""}
                    {together}
                    {status.renewable ? ", renouvelé automatiquement" : ""}
                  </span>
                  <button type="button" className="button" onClick={() => void connect()} disabled={signIn.busy}>
                    Se reconnecter
                  </button>
                  <button type="button" className="button button--quiet-danger" onClick={() => void disconnect()}>
                    Se déconnecter
                  </button>
                </>
              ) : (
                <>
                  <button
                    type="button"
                    className="button button--primary"
                    onClick={() => void connect()}
                    disabled={signIn.busy || !current.url || (!custom && !current.auth.client_id)}
                  >
                    {signIn.busy ? "Termine la connexion dans le navigateur" : google ? "Se connecter à Google" : "Se connecter"}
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
          )}

          <Toggle
            checked={current.enabled}
            onChange={(enabled) => change({ enabled })}
            label="Proposer ses outils au modèle"
          />
          <div className="row">
            <button
              type="button"
              className="button"
              onClick={() => void test()}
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
        </div>
      )}
    </Section>
  );
}
