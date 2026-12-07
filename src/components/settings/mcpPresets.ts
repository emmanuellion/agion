import type { McpServer } from "../../lib/types";

/** A ready-made MCP server: the user only brings credentials. */
export interface McpPreset {
  id: string;
  label: string;
  description: string;
  /** Short name given to the server, prefix of its tools. */
  name: string;
  server: Partial<McpServer>;
  /** How to get the credentials, shown in the form. */
  help: string;
  link?: { label: string; url: string };
}

const GOOGLE_HELP =
  "Dans un projet Google Cloud : active l'API du service et son serveur MCP, configure l'écran de consentement (ajoute-toi comme utilisateur test), puis crée un ID client OAuth « Application de bureau » en cochant « Use this client for an AI-powered agent ». Colle ici l'ID et le secret, enregistre, puis clique sur « Se connecter à Google ». Le même client sert pour Gmail, Drive et Agenda : une seule connexion suffit pour tous les services qui le partagent.";
const GOOGLE_LINK = {
  label: "Guide Google",
  url: "https://developers.google.com/workspace/guides/configure-mcp-servers",
};
const scope = (name: string) => `https://www.googleapis.com/auth/${name}`;

function google(url: string, scopes: string[]): Partial<McpServer> {
  return {
    transport: "http",
    url,
    auth: {
      kind: "oauth",
      token: "",
      client_id: "",
      client_secret: "",
      scopes: scopes.map(scope),
      issuer: "https://accounts.google.com",
    },
  };
}

export const MCP_PRESETS: McpPreset[] = [
  {
    id: "github",
    label: "GitHub",
    description: "Dépôts, issues, pull requests, actions",
    name: "github",
    server: {
      transport: "http",
      url: "https://api.githubcopilot.com/mcp/",
      auth: { kind: "bearer", token: "", client_id: "", client_secret: "", scopes: [], issuer: "" },
    },
    help: "Crée un jeton d'accès personnel sur GitHub et colle-le ici. Pour n'autoriser que la lecture, termine l'adresse par /readonly.",
    link: {
      label: "Créer un jeton",
      url: "https://github.com/settings/personal-access-tokens/new",
    },
  },
  {
    id: "gmail",
    label: "Gmail",
    description: "Lire, chercher, rédiger des brouillons, classer",
    name: "gmail",
    // v1: the full version. Its confirmations (MCP 2026-07-28 input_required) open the approval dialog.
    server: google("https://gmailmcp.googleapis.com/mcp/v1", [
      "gmail.readonly",
      "gmail.compose",
      "gmail.modify",
    ]),
    help: GOOGLE_HELP,
    link: GOOGLE_LINK,
  },
  {
    id: "google-drive",
    label: "Google Drive",
    description: "Chercher, lire et créer des fichiers",
    name: "drive",
    server: google("https://drivemcp.googleapis.com/mcp/v1", ["drive.readonly", "drive.file"]),
    help: GOOGLE_HELP,
    link: GOOGLE_LINK,
  },
  {
    id: "google-calendar",
    label: "Google Agenda",
    description: "Événements, disponibilités, invitations",
    name: "agenda",
    server: google("https://calendarmcp.googleapis.com/mcp/v1", [
      "calendar.calendarlist.readonly",
      "calendar.events.readonly",
      "calendar.events.freebusy",
      "calendar.events",
    ]),
    help: GOOGLE_HELP,
    link: GOOGLE_LINK,
  },
  {
    id: "custom-http",
    label: "Autre serveur en ligne",
    description: "Une adresse https, avec ou sans connexion",
    name: "serveur",
    server: { transport: "http" },
    help: "L'adresse du serveur MCP (Streamable HTTP). Avec « Connexion », Agion trouve le service d'autorisation tout seul ; l'ID client n'est utile que si le service ne l'attribue pas automatiquement.",
  },
  {
    id: "custom-stdio",
    label: "Autre serveur local",
    description: "Une commande lancée sur cet ordinateur",
    name: "serveur",
    server: { transport: "stdio" },
    help: "Le serveur est lancé sur ton ordinateur, avec tes droits et sans bac à sable : n'ajoute que des serveurs de confiance.",
  },
];

export function blankServer(name: string): McpServer {
  return {
    name,
    transport: "stdio",
    command: "",
    args: [],
    env: {},
    url: "",
    headers: {},
    auth: { kind: "none", token: "", client_id: "", client_secret: "", scopes: [], issuer: "" },
    preset: "",
    enabled: true,
  };
}

/** A new server from a preset. A Google client already entered is reused. */
export function fromPreset(preset: McpPreset, existing: McpServer[]): McpServer {
  const taken = new Set(existing.map((server) => server.name));
  let name = preset.name;
  for (let n = 2; taken.has(name); n += 1) name = `${preset.name}-${n}`;
  const server: McpServer = { ...blankServer(name), ...preset.server, preset: preset.id };
  if (server.auth.issuer === "https://accounts.google.com") {
    const known = existing.find(
      (other) => other.auth?.issuer === server.auth.issuer && other.auth.client_id,
    );
    if (known) {
      server.auth = {
        ...server.auth,
        client_id: known.auth.client_id,
        client_secret: known.auth.client_secret,
      };
    }
  }
  return server;
}

export function presetOf(server: McpServer): McpPreset | undefined {
  return MCP_PRESETS.find((preset) => preset.id === server.preset);
}
