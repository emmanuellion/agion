import { useEffect, useRef, useState } from "react";
import { ChevronRight, Plus, Trash2 } from "lucide-react";
import type { McpAuth, McpAuthStatus, McpServer } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { cn } from "../../lib/format";
import { Section, patchTools, type TabProps } from "./fields";
import { MCP_PRESETS, fromPreset } from "./mcpPresets";
import {
  McpServerForm,
  isHttp,
  joinCommand,
  sharingOf,
  type Probe,
  type SignIn,
} from "./McpServerForm";

function host(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

function describe(
  server: McpServer,
  status: McpAuthStatus | undefined,
): { text: string; incomplete: boolean } {
  const off = server.enabled ? "" : "Désactivé, ";
  if (isHttp(server)) {
    if (!server.url) return { text: "Adresse à saisir", incomplete: true };
    if (server.auth.kind === "bearer" && !server.auth.token)
      return { text: `${off}jeton à saisir`, incomplete: true };
    if (server.auth.kind === "oauth" && !status?.connected) {
      return { text: `${off}${host(server.url)}, connexion requise`, incomplete: true };
    }
    return {
      text: `${off}${host(server.url)}${server.auth.kind === "oauth" ? ", connecté" : ""}`,
      incomplete: false,
    };
  }
  if (!server.command) return { text: "Commande à saisir", incomplete: true };
  return { text: `${off}${joinCommand(server)}`, incomplete: false };
}

interface ListProps {
  servers: McpServer[];
  statuses: Record<string, McpAuthStatus>;
  shown: number | null;
  picking: boolean;
  onSelect: (index: number) => void;
  onRemove: (index: number) => void;
  onTogglePicking: () => void;
}

function McpServerList({
  servers,
  statuses,
  shown,
  picking,
  onSelect,
  onRemove,
  onTogglePicking,
}: ListProps) {
  return (
    <ul className="connections">
      {servers.map((server, index) => {
        const meta = describe(server, statuses[server.name]);
        return (
          <li key={index} className={cn("connection", index === shown && "is-open")}>
            <button
              type="button"
              className="connection__main"
              onClick={() => onSelect(index)}
              aria-current={index === shown}
            >
              <span className="connection__name">{server.name || "Sans nom"}</span>
              <span className={cn("connection__meta", meta.incomplete && "is-incomplete")}>
                {meta.text}
              </span>
            </button>
            <button
              type="button"
              className="icon-button connection__remove"
              aria-label={`Supprimer ${server.name}`}
              title="Supprimer"
              onClick={() => onRemove(index)}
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
          onClick={onTogglePicking}
          aria-expanded={picking}
        >
          <Plus size={15} aria-hidden />
          Ajouter un serveur MCP
        </button>
      </li>
    </ul>
  );
}

function McpPresetPicker({ onPick }: { onPick: (presetId: string) => void }) {
  return (
    <ul className="choices" aria-label="Serveurs MCP proposés">
      {MCP_PRESETS.map((item) => (
        <li key={item.id}>
          <button type="button" className="choice" onClick={() => onPick(item.id)}>
            <span className="choice__name">{item.label}</span>
            <span className="choice__meta">{item.description}</span>
          </button>
        </li>
      ))}
    </ul>
  );
}

export function McpServers({ draft, update, expert }: TabProps) {
  const servers = draft.tools.mcp_servers;
  const [open, setOpen] = useState<number | null>(null);
  const [picking, setPicking] = useState(false);
  const [probe, setProbe] = useState<Probe | null>(null);
  const [statuses, setStatuses] = useState<Record<string, McpAuthStatus>>({});
  const [signIn, setSignIn] = useState<SignIn>({ busy: false });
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
  const changeAuth = (patch: Partial<McpAuth>) =>
    current && change({ auth: { ...current.auth, ...patch } });
  const select = (index: number) => {
    setOpen(index);
    setPicking(false);
    setSignIn({ busy: false });
    resetProbe();
  };
  const add = (presetId: string) => {
    const preset = MCP_PRESETS.find((item) => item.id === presetId);
    if (!preset) return;
    save([...servers, fromPreset(preset, servers)]);
    select(servers.length);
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
      const scopes = [
        ...new Set(sharingOf(servers, current).flatMap((server) => server.auth.scopes)),
      ];
      await api.mcpConnect({ ...current, auth: { ...current.auth, scopes } });
      setSignIn({ busy: false });
    } catch (cause) {
      setSignIn({ busy: false, error: errorMessage(cause) });
    }
    void refreshStatuses();
  };
  const disconnect = async () => {
    if (!current) return;
    await api.mcpDisconnect(current).catch(() => undefined);
    void refreshStatuses();
  };

  return (
    <Section
      title="Serveurs MCP"
      description="Branche des services externes (GitHub, Gmail, Drive, Agenda…) ou tes propres serveurs MCP. Chaque outil alourdit chaque requête : avec un petit modèle, garde-en peu d'actifs."
    >
      <McpServerList
        servers={servers}
        statuses={statuses}
        shown={shown}
        picking={picking}
        onSelect={select}
        onRemove={remove}
        onTogglePicking={() => setPicking((value) => !value)}
      />
      {picking && <McpPresetPicker onPick={add} />}
      {current && (
        <McpServerForm
          key={shown}
          server={current}
          servers={servers}
          index={shown!}
          expert={expert}
          status={statuses[current.name]}
          signIn={signIn}
          probe={probe}
          change={change}
          changeAuth={changeAuth}
          onConnect={() => void connect()}
          onDisconnect={() => void disconnect()}
          onTest={() => void test()}
        />
      )}
    </Section>
  );
}
