import { useRef, useState } from "react";
import { ChevronRight, Plus, Trash2 } from "lucide-react";
import type { McpServer, McpTool } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { cn } from "../../lib/format";
import { Field, Section, Toggle, patchTools, type TabProps } from "./fields";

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

function envText(env: Record<string, string>): string {
  return Object.entries(env)
    .map(([key, value]) => `${key}=${value}`)
    .join("\n");
}

function parseEnv(text: string): Record<string, string> {
  const env: Record<string, string> = {};
  for (const line of text.split("\n")) {
    const at = line.indexOf("=");
    if (at > 0) env[line.slice(0, at).trim()] = line.slice(at + 1).trim();
  }
  return env;
}

type Probe = { tools: McpTool[] } | { error: string } | "running";

export function McpServers({ draft, update }: TabProps) {
  const servers = draft.tools.mcp_servers;
  const [open, setOpen] = useState<number | null>(null);
  const [probe, setProbe] = useState<Probe | null>(null);
  // Bumped on every change: a test answering late must not land under another server.
  const attempt = useRef(0);
  const resetProbe = () => {
    attempt.current += 1;
    setProbe(null);
  };
  const shown = open !== null && open < servers.length ? open : null;
  const current = shown !== null ? servers[shown] : null;

  const save = (list: McpServer[]) => patchTools(update, { mcp_servers: list });
  const change = (patch: Partial<McpServer>) => {
    if (shown === null) return;
    save(servers.map((server, index) => (index === shown ? { ...server, ...patch } : server)));
    resetProbe();
  };
  const add = () => {
    const taken = new Set(servers.map((server) => server.name));
    let name = "serveur";
    for (let n = 2; taken.has(name); n += 1) name = `serveur-${n}`;
    save([...servers, { name, command: "", args: [], env: {}, enabled: true }]);
    setOpen(servers.length);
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
  const duplicate =
    current !== null && servers.some((server, index) => index !== shown && server.name === current.name);

  return (
    <Section
      title="Serveurs MCP"
      description="Ajoute les outils d'un serveur MCP (GitHub, base de données, Notion…). Il est lancé sur ton ordinateur, avec tes droits et sans bac à sable : n'ajoute que des serveurs de confiance. Chaque outil alourdit chaque requête, garde-en peu avec un petit modèle."
    >
      <ul className="connections">
        {servers.map((server, index) => (
          <li key={index} className={cn("connection", index === shown && "is-open")}>
            <button
              type="button"
              className="connection__main"
              onClick={() => {
                setOpen(index);
                resetProbe();
              }}
              aria-current={index === shown}
            >
              <span className="connection__name">{server.name || "Sans nom"}</span>
              <span className={cn("connection__meta", !server.command && "is-incomplete")}>
                {server.command
                  ? `${server.enabled ? "" : "Désactivé, "}${joinCommand(server)}`
                  : "Commande à saisir"}
              </span>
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
        ))}
        <li>
          <button type="button" className="connection__add" onClick={add}>
            <Plus size={15} aria-hidden />
            Ajouter un serveur MCP
          </button>
        </li>
      </ul>

      {current && (
        <div className="mcp-form" key={shown}>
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
            <Field label="Variables d'environnement" hint="Une par ligne : NOM=valeur. Pour un jeton d'accès, par exemple." wide>
              <textarea
                rows={2}
                defaultValue={envText(current.env)}
                placeholder="GITHUB_TOKEN=..."
                spellCheck={false}
                onChange={(event) => change({ env: parseEnv(event.target.value) })}
              />
            </Field>
          </div>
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
              disabled={!current.command || probe === "running"}
            >
              {probe === "running" ? "Démarrage du serveur" : "Tester"}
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
