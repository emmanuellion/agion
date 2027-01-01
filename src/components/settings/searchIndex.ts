import { MAC } from "../../lib/format";
import { plain } from "../../lib/format";
import { REMOTE } from "../../lib/host";
import type { SettingsTab } from "../../lib/types";

/** One setting the search can lead to. */
export interface SettingEntry {
  tab: SettingsTab;
  /** Its label on screen, word for word: the search shows it, then finds it in the tab. */
  label: string;
  /** Shown only with "Réglages avancés": opening it turns them on. */
  expert?: boolean;
  /** Other words people look for it with. */
  keywords?: string;
  /** The setting sits inside a connection: the search opens it first. */
  connection?: "local" | "api";
  /** Label shown instead when that connection does not exist. */
  anchor?: string;
  /** Of the app on a computer only: not there for an Agion on a server. */
  here?: boolean;
}

const LOCAL = { tab: "models", connection: "local", anchor: "Connexions" } as const;
const LOCAL_EXPERT = { ...LOCAL, expert: true } as const;

/**
 * The settings by tab, in the order of the screen. A test opens every one of
 * them: a label renamed in a tab and not here fails it.
 */
export const SETTINGS: SettingEntry[] = [
  { tab: "appearance", label: "Thème", keywords: "apparence sombre clair couleurs dark mode" },
  {
    tab: "appearance",
    label: "Ambiance",
    keywords:
      "apparence palette couleurs sable ardoise mousse encre lagon lavande pivoine miel contraste noir",
  },
  { tab: "appearance", label: "Couleur principale", keywords: "apparence accent personnaliser" },
  { tab: "general", label: "Langue de l'interface", keywords: "français anglais english language" },
  {
    tab: "general",
    label: "Jouer un son à la fin d'une réponse",
    keywords: "bruit audio alerte notification validation",
  },
  { tab: "appearance", label: "Largeur de la conversation", keywords: "affichage colonne taille" },
  {
    tab: "appearance",
    label: "Suggestions d'accueil",
    keywords: "demandes proposées boutons exemples démarrage",
  },
  {
    tab: "permissions",
    label: "Workspace",
    keywords: "espace de travail dossier répertoire workspace",
  },
  {
    tab: "general",
    label: "Lancer Agion à l'ouverture de session",
    here: true,
    keywords: "démarrage automatique login tâches planifiées",
  },
  {
    tab: "general",
    label: "Garder Agion actif quand je ferme la fenêtre",
    here: true,
    keywords: "arrière-plan fond quitter fermer tâches planifiées",
  },
  {
    tab: "general",
    label: "Afficher Agion sur mon profil Discord",
    here: true,
    keywords: "activité statut rich presence jeu visible confidentialité",
  },
  {
    tab: "general",
    label: "Télécharger les nouvelles versions",
    here: true,
    keywords: "mise à jour automatique update version github",
  },
  {
    tab: "general",
    label: "Recherche par le sens",
    keywords: "conversations sémantique embeddings mots synonymes retrouver historique",
  },
  {
    tab: "storage",
    label: "Emplacements",
    expert: true,
    keywords: "données journaux logs fichiers conversations sauvegarde",
  },

  {
    tab: "models",
    label: "Connexions",
    keywords:
      "api clé service deepseek openai mistral anthropic claude azure xai grok ollama modèle en ligne adresse",
  },
  {
    tab: "providers",
    label: "Comptes",
    keywords:
      "fournisseurs provider revendeur claude code codex chatgpt gemini opencode cursor agent abonnement openrouter commandcode fireworks hugging face cloudflare clé api modèles",
  },
  {
    ...LOCAL,
    connection: "api",
    label: "Consommation et crédit",
    keywords: "coût prix solde restant montant dépense tokens alerte seuil tarif",
  },
  {
    ...LOCAL,
    connection: "api",
    label: "En-têtes HTTP",
    expert: true,
    keywords: "header entête session organisation azure commandcode",
  },
  { ...LOCAL, label: "Model local", keywords: "modèle gguf fichier llama hors ligne" },
  { ...LOCAL, label: "Serveur local", keywords: "llama-server programme" },
  { ...LOCAL, label: "Démarrer le serveur à l'ouverture d'Agion", keywords: "lancement auto" },
  {
    ...LOCAL,
    label: "Décharger le model quand il ne sert pas",
    keywords: "modèle mémoire ram inactivité libérer",
  },
  {
    ...LOCAL,
    label: "Garder les conversations lues sur le disque",
    keywords: "cache kv reprendre relire vitesse redémarrage",
  },
  { ...LOCAL_EXPERT, label: "Lecture d'images (facultatif)", keywords: "vision mmproj photo" },
  {
    ...LOCAL_EXPERT,
    expert: false,
    label: "Context window",
    keywords: "contexte fenêtre fenêtre tokens ctx longueur limites étapes",
  },
  { ...LOCAL_EXPERT, label: "Couches sur le GPU", keywords: "carte graphique accélération" },
  { ...LOCAL_EXPERT, label: "Port", keywords: "réseau adresse" },
  { ...LOCAL_EXPERT, label: "Threads", keywords: "processeur cpu cœurs" },
  {
    ...LOCAL_EXPERT,
    label: "Requêtes en parallèle",
    keywords: "plusieurs conversations en même temps simultanées",
  },
  { ...LOCAL_EXPERT, label: "Cache KV", keywords: "quantification mémoire" },
  { ...LOCAL_EXPERT, label: "Délai de démarrage", keywords: "attente chargement timeout" },
  { ...LOCAL_EXPERT, label: "Arguments supplémentaires", keywords: "options ligne de commande" },
  { ...LOCAL_EXPERT, label: "Flash attention" },
  { ...LOCAL_EXPERT, label: "Désactiver le repack" },
  { ...LOCAL_EXPERT, label: "Mode faible mémoire", keywords: "ram" },

  {
    tab: "instructions",
    label: "Custom instructions",
    keywords: "consignes personnelles instructions prompt système ton style préférences",
  },
  {
    tab: "agent",
    label: "Effort",
    keywords: "réflexion raisonnement effort penser avant de répondre",
  },
  {
    tab: "limits",
    label: "Passer à un model de secours",
    keywords: "modèle remplacement fallback limite usage quota abonnement épuisé crédit",
  },
  {
    tab: "limits",
    label: "Étapes par message",
    expert: false,
    keywords: "limite maximum tours interrompu arrêt",
  },
  {
    tab: "limits",
    label: "Alertes et arrêts",
    keywords:
      "limite dépense coût argent budget prix tokens minutes subagent boucle objectif goal tâche journée plafond",
  },
  { tab: "agent", label: "Longueur d'une réponse", expert: true, keywords: "tokens maximum" },
  {
    tab: "limits",
    label: "Auto-compact",
    keywords:
      "taille d'une conversation contexte tokens résumé compacter usage abonnement crédit cache",
  },
  {
    tab: "limits",
    label: "Compacter sans résumé",
    keywords: "compact relevé conversation contexte local rapide tokens",
  },
  {
    tab: "limits",
    label: "Taille d'un tool result",
    expert: true,
    keywords: "résultat d'outil caractères",
  },
  {
    tab: "agent",
    label: "Temperature",
    expert: true,
    keywords: "température créativité hasard génération",
  },
  { tab: "agent", label: "Top-p", expert: true, keywords: "génération échantillonnage" },
  {
    tab: "agent",
    label: "Renvoyer le thinking au model",
    keywords: "réflexion modèle",
    expert: true,
  },
  {
    tab: "agent",
    label: "Tool calls contraints par grammaire",
    expert: true,
    keywords: "appels d'outils json structuré",
  },

  {
    tab: "skills",
    label: "Activer des skills",
    keywords: "compétences skills savoir-faire méthodes",
  },
  {
    tab: "skills",
    label: "Importer des skills",
    keywords: "claude code codex cursor opencode agents comptes copier récupérer",
  },
  {
    tab: "plugins",
    label: "Installer un plugin",
    keywords: "extensions compétences serveurs mcp github ajouter paquet",
  },
  {
    tab: "appearance",
    label: "Compteur de tokens",
    keywords: "entrée sortie cache coût consommation intégré",
  },
  {
    tab: "appearance",
    label: "Minuteur du cache",
    keywords: "expire expiration décompte compte à rebours temps restant intégré",
  },
  { tab: "memory", label: "Ce que l'agent retient", keywords: "mémoire souvenirs notes oublier" },
  {
    tab: "tasks",
    label: "Lancements automatiques",
    keywords:
      "tâches planifiées programmer horaire chaque jour récurrent automatique heure déclencheur événement fichier déposé dossier surveillé pull request ci échec model provider effort",
  },

  {
    tab: "voice",
    label: "Dicter à la voix",
    keywords: "micro dictée voix whisper transcription parler enregistrer audio",
    here: true,
  },
  {
    tab: "voice",
    label: "Langue",
    keywords: "dictée voix français english langue parler",
    here: true,
  },
  {
    tab: "voice",
    label: "Microphone",
    keywords: "micro autorisation macos permission dictée bloqué refusé",
    here: true,
  },
  {
    tab: "voice",
    label: "Lecture à voix haute",
    keywords: "écouter synthèse vocale voix vitesse lire réponse audio",
  },
  {
    tab: "usage",
    label: "Consommation par jour",
    keywords: "bilan usage tokens coût prix dépense statistiques cache économie projet model",
  },
  {
    tab: "usage",
    label: "Flamme",
    keywords: "keep warm garder cache pause rentable relecture",
  },
  {
    tab: "storage",
    label: "Place occupée",
    keywords: "stockage disque espace vider supprimer model cache go sauvegardes images",
  },
  {
    tab: "server",
    label: "Synchroniser mes conversations",
    keywords: "synchronisation vps autre ordinateur serveur sessions copie ssh sftp",
  },
  {
    tab: "server",
    label: "Espace sur le serveur",
    keywords: "disque place corbeille restaurer vps conversations supprimées",
  },
  {
    tab: "server",
    label: "Pont vers le serveur",
    keywords: "banc vps ssh clé phrase de passe accès agent ouvrir fermer",
  },
  {
    tab: "storage",
    label: "Journal des erreurs",
    keywords: "plantage crash panne bug log fichier",
  },
  {
    tab: "storage",
    label: "Désinstaller Agion",
    here: true,
    keywords: "désinstallation supprimer enlever retirer application corbeille uninstall",
  },
  { tab: "tools", label: "Python", keywords: "scripts word excel powerpoint pdf" },
  { tab: "tools", label: "Commandes shell", keywords: "terminal bash ligne de commande" },
  {
    tab: "tools",
    label: "Souris et clavier",
    keywords: "contrôle ordinateur computer use écran cliquer taper",
  },
  { tab: "subagents", label: "Subagents", keywords: "sous-agents déléguer second agent" },
  {
    tab: "subagents",
    label: "Models des subagents",
    keywords: "modèles des sous-agents exclure bannir interdire bloquer autoriser déléguer",
  },
  {
    tab: "subagents",
    label: "Subagents personnalisés",
    keywords: "sous-agents rôle créer nom consignes prompt relecteur testeur",
    anchor: "Subagents",
  },
  {
    tab: "mcp",
    label: "Serveurs MCP",
    keywords: "connecteurs extensions outils externes prompts ressources google github",
  },
  {
    tab: "agent",
    label: "Contrôler la réponse de l'agent",
    keywords: "preuve vérifié testé tests passent mensonge faux journal contrôle",
  },
  {
    tab: "agent",
    label: "Faire relire le travail par un autre model",
    keywords: "modèle relecture reviewer review vérification second avis bugs",
  },
  {
    tab: "hooks",
    label: "Hooks",
    keywords:
      "crochets automatique après modification formatage format tests lint commande avant bloquer interdire",
  },
  {
    tab: "toollist",
    label: "Tools proposés au model",
    expert: true,
    keywords: "outils proposés au modèle désactiver retirer un outil liste",
  },

  { tab: "web", label: "Recherche sur le web", keywords: "internet" },
  { tab: "web", label: "Lecture de pages et téléchargement", keywords: "internet sites url" },
  {
    tab: "web",
    label: "Moteur",
    keywords: "recherche duckduckgo brave tavily searxng clé",
  },
  { tab: "web", label: "Résultats par recherche", expert: true, keywords: "nombre" },
  {
    tab: "web",
    label: "Domaines autorisés",
    expert: true,
    keywords: "sites liste blanche restreindre",
  },

  ...(MAC
    ? [
        {
          tab: "permissions",
          label: "Autorisations de macOS",
          keywords: "ouvrir quand même bloqué gatekeeper signature apple",
        } as const,
      ]
    : []),
  {
    tab: "permissions",
    label: "Validation des actions",
    keywords: "approbation accord confirmer demander toujours autoriser sans validation",
  },
  {
    tab: "permissions",
    label: "Sandbox pour Python et le shell",
    keywords: "bac à sable sandbox isolation sécurité",
  },
  {
    tab: "permissions",
    label: "Sandbox de Claude Code et de Codex",
    keywords: "bac à sable sandbox isolation sécurité agents de l'ordinateur",
  },
  {
    tab: "permissions",
    label: "Mode restreint",
    keywords:
      "sécurité accès complet disque images fichiers hors de l'espace de travail dossiers accessibles",
  },
  {
    tab: "rules",
    label: "Toujours autorisé",
    keywords: "règles permissions acceptées accord retirer redemander commandes",
  },
  { tab: "audit", label: "Journal d'audit", expert: true, keywords: "historique actions" },
];

/** Most results listed: past that, more letters narrow it down better than a longer list. */
const MAX_RESULTS = 8;

/**
 * Settings that hold every word of the query, in their label or their
 * keywords. Those whose label matches come first, then the screen order.
 */
export function searchSettings(query: string, entries: SettingEntry[] = SETTINGS): SettingEntry[] {
  const words = plain(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const ranked = entries.flatMap((entry, order) => {
    if (REMOTE && entry.here) return [];
    const label = plain(entry.label);
    const all = `${label} ${plain(entry.keywords ?? "")}`;
    if (!words.every((word) => all.includes(word))) return [];
    const rank = label.startsWith(words[0])
      ? 0
      : words.every((word) => label.includes(word))
        ? 1
        : 2;
    return [{ entry, rank, order }];
  });
  return ranked
    .sort((a, b) => a.rank - b.rank || a.order - b.order)
    .slice(0, MAX_RESULTS)
    .map((item) => item.entry);
}
