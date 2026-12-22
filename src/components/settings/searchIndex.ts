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
  /** The setting sits inside a connection of Modèles: the search opens it first. */
  connection?: "local" | "api";
  /** Label shown instead when that connection does not exist. */
  anchor?: string;
}

const LOCAL = { tab: "models", connection: "local", anchor: "Connexions" } as const;
const LOCAL_EXPERT = { ...LOCAL, expert: true } as const;

/**
 * The settings by tab, in the order of the screen. A test opens every one of
 * them: a label renamed in a tab and not here fails it.
 */
export const SETTINGS: SettingEntry[] = [
  { tab: "general", label: "Thème", keywords: "apparence sombre clair couleurs dark mode" },
  { tab: "general", label: "Largeur de la conversation", keywords: "affichage colonne taille" },
  {
    tab: "general",
    label: "Suggestions d'accueil",
    keywords: "demandes proposées boutons exemples démarrage",
  },
  { tab: "general", label: "Espace de travail", keywords: "dossier répertoire workspace" },
  {
    tab: "general",
    label: "Lancer Agion à l'ouverture de session",
    keywords: "démarrage automatique login tâches planifiées",
  },
  {
    tab: "general",
    label: "Garder Agion actif quand je ferme la fenêtre",
    keywords: "arrière-plan fond quitter fermer tâches planifiées",
  },
  {
    tab: "general",
    label: "Télécharger les nouvelles versions",
    keywords: "mise à jour automatique update version github",
  },
  {
    tab: "general",
    label: "Emplacements",
    expert: true,
    keywords: "données journaux logs fichiers conversations sauvegarde",
  },

  {
    tab: "models",
    label: "Connexions",
    keywords:
      "api clé service fournisseur openrouter deepseek openai mistral anthropic claude azure xai grok fireworks modèle en ligne adresse",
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
  { ...LOCAL, label: "Modèle local", keywords: "gguf fichier llama hors ligne" },
  { ...LOCAL, label: "Serveur local", keywords: "llama-server programme" },
  { ...LOCAL, label: "Démarrer le serveur à l'ouverture d'Agion", keywords: "lancement auto" },
  {
    ...LOCAL,
    label: "Décharger le modèle quand il ne sert pas",
    keywords: "mémoire ram inactivité libérer",
  },
  { ...LOCAL_EXPERT, label: "Lecture d'images (facultatif)", keywords: "vision mmproj photo" },
  {
    ...LOCAL_EXPERT,
    expert: false,
    label: "Taille du contexte",
    keywords: "fenêtre tokens ctx longueur limites étapes",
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
    tab: "agent",
    label: "Consignes personnelles",
    keywords: "instructions prompt système ton style préférences",
  },
  { tab: "agent", label: "Réflexion", keywords: "raisonnement effort penser avant de répondre" },
  {
    tab: "agent",
    label: "Étapes par message",
    expert: false,
    keywords: "limite maximum tours interrompu arrêt",
  },
  { tab: "agent", label: "Longueur d'une réponse", expert: true, keywords: "tokens maximum" },
  { tab: "agent", label: "Taille d'un résultat d'outil", expert: true, keywords: "caractères" },
  { tab: "agent", label: "Température", expert: true, keywords: "créativité hasard génération" },
  { tab: "agent", label: "Top-p", expert: true, keywords: "génération échantillonnage" },
  { tab: "agent", label: "Renvoyer la réflexion au modèle", expert: true },
  {
    tab: "agent",
    label: "Appels d'outils contraints par grammaire",
    expert: true,
    keywords: "json structuré",
  },

  { tab: "skills", label: "Activer des compétences", keywords: "skills savoir-faire méthodes" },
  {
    tab: "plugins",
    label: "Installer un plugin",
    keywords: "extensions compétences serveurs mcp github ajouter paquet",
  },
  { tab: "memory", label: "Ce que l'agent retient", keywords: "mémoire souvenirs notes oublier" },
  {
    tab: "tasks",
    label: "Lancements automatiques",
    keywords: "tâches planifiées programmer horaire chaque jour récurrent automatique heure",
  },

  { tab: "tools", label: "Python", keywords: "scripts word excel powerpoint pdf" },
  { tab: "tools", label: "Commandes shell", keywords: "terminal bash ligne de commande" },
  { tab: "tools", label: "Sous-agents", keywords: "déléguer second agent" },
  {
    tab: "tools",
    label: "Serveurs MCP",
    keywords: "connecteurs extensions outils externes prompts ressources google github",
  },
  {
    tab: "tools",
    label: "Outils proposés au modèle",
    expert: true,
    keywords: "désactiver retirer un outil liste",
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

  {
    tab: "permissions",
    label: "Validation des actions",
    keywords: "approbation accord confirmer demander toujours autoriser sans validation",
  },
  {
    tab: "permissions",
    label: "Bac à sable pour Python et le shell",
    keywords: "sandbox isolation sécurité",
  },
  {
    tab: "permissions",
    label: "Autres dossiers accessibles",
    expert: true,
    keywords: "chemins hors de l'espace de travail",
  },
  {
    tab: "permissions",
    label: "Autoriser tout l'ordinateur",
    expert: true,
    keywords: "accès complet disque hors de l'espace de travail",
  },
  { tab: "permissions", label: "Journal d'audit", expert: true, keywords: "historique actions" },
];

/** Lower case, without accents: « Température » is found by « temperature ». */
const plain = (text: string) =>
  text
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase();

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
