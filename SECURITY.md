# Sécurité d'Agion

Cette page décrit le modèle de menace de la version 0.1 et les limites à connaître avant de laisser un modèle local agir sur ton ordinateur.

## Modèle de confiance

Agion relie quatre acteurs :

1. **L'utilisateur** — décide du dossier de travail, des approbations et des réglages.
2. **Le modèle Olala** — génère du texte et des appels d'outils ; il n'est pas digne de confiance.
3. **Les contenus web** — pages et extraits de recherche ; hostiles par défaut (prompt injection).
4. **Le système** — fichiers, processus, réseau local de l'utilisateur.

Le modèle et le web sont traités comme **non fiables**. Toutes les actions passent par le backend Rust, jamais directement par la WebView.

## Contrôles implémentés

### Confinement des fichiers

`PathGuard` (src-tauri/src/security.rs) :

- expansion de `~`, résolution relative dans l'espace de travail ;
- canonicalisation de l'ancêtre existant, puis ré-attachement du suffixe ;
- refus des liens symboliques cassés ;
- refus des chemins hors espace de travail, sauf option explicite ;
- comparaison insensible à la casse sous Windows ;
- refus de supprimer la racine de l'espace de travail, la racine système ou le dossier personnel ;
- suppression d'un lien symbolique = suppression du lien, pas de sa cible.

### Approbations

Trois modes (`auto_safe` par défaut) :

| Action | Tout demander | Sûr | Tout autoriser |
|---|---|---|---|
| Lecture locale | demande | auto | auto |
| Recherche / lecture web | demande | auto | auto |
| Écriture, déplacement, création | demande | **demande** | auto |
| Suppression | demande | **demande** | auto |
| Commande shell | demande | **demande** | auto |
| Chemin hors espace de travail | demande | **demande** | auto |

Une approbation vaut pour **un seul appel**, sauf « Toujours autoriser », qui enregistre une règle dans `config.json` :

- une commande : son texte exact, dans le même dossier. Rien n'est accepté sur son début, donc ni `&& …` ni une option ajoutée ;
- une requête ou une page : la méthode ou l'action, et l'origine exacte (schéma, domaine, port) ;
- un autre outil : toutes ses actions du même genre.

Une suppression, un chemin hors de l'espace de travail et une commande qui contient une clé demandent un accord à chaque fois. Les règles ne servent qu'en mode sûr, tâches planifiées et sous-agents compris. Toujours autoriser Python revient à laisser l'agent exécuter tout code dans ce dossier, dans les limites du bac à sable s'il est actif.

Une approbation expire après 300 s et est annulée si l'utilisateur arrête la génération.

### Réseau

`fetch_url` :

- schémas `http` et `https` uniquement ;
- refus de `localhost`, `.local`, loopback, RFC1918, link-local, CGNAT, multicast, broadcast et IPv6 unique-local ;
- résolution DNS vérifiée avant chaque requête et à chaque redirection (5 maximum) ;
- corps limité à 4 Mio et texte extrait limité ;
- pas de PDF, d'images, d'audio ou de vidéo.

`web_search` interroge uniquement les fournisseurs configurés (DuckDuckGo, Brave, Tavily, SearXNG). Les résultats sont injectés dans le prompt avec un avertissement explicite.

### Rendu et WebView

- Markdown rendu par `react-markdown` **sans HTML brut** ; pas de `dangerouslySetInnerHTML`.
- Les images distantes ne sont pas chargées (elles sont affichées comme lien) afin d'éviter les pixels de suivi.
- Les liens externes sont ouverts par le plugin `opener`, pas dans la WebView.
- Une CSP restrictive autorise uniquement les ressources locales, l'IPC Tauri et le HMR de développement ; aucun script distant n'est chargé.

### Import du modèle

- Le modèle trouvé à côté de l'installateur est importé par **lien physique**
  (ou copie si le volume diffère) dans les données d'Agion.
- Le chemin d'origine est remplacé par le chemin importé ; supprimer le dossier
  de distribution ne casse pas l'app.
- Les poids Olala ne sont pas inclus dans le dépôt source. Leur redistribution
  est soumise à leur propre licence ; l'utilisateur qui construit le zip doit
  vérifier qu'il a le droit de les partager.

### Journal d'audit

Chaque exécution d'outil écrit une ligne JSONL dans `audit.jsonl` :

```json
{"kind":"tool","session_id":"…","tool":"read_file","ok":true,"duration_ms":12,"summary":"Lire « notes.txt »","output":"…"}
{"kind":"approval","session_id":"…","allowed":false}
```

Les arguments complets ne sont pas journalisés (seulement le résumé et une sortie tronquée à 1 500 caractères) pour limiter les fuites de contenu sensible.

### Serveur local

- `llama-server` écoute uniquement sur `127.0.0.1`.
- Une **clé API éphémère** est générée à chaque démarrage et passée via `--api-key` ; le client Rust l'envoie en `Authorization: Bearer`. Une requête sans clé reçoit `401`, ce qui empêche une page web ouverte dans le navigateur d'utiliser le modèle local.
- La clé n'est jamais exposée à la WebView ni journalisée. Elle reste visible dans la ligne de commande du processus (`ps`) pour un utilisateur local, ce qui est acceptable sur un poste mono-utilisateur mais pas dans un environnement multi-utilisateurs.

### Secrets

- Les clés Brave/Tavily sont stockées dans `config.json`, permissions `0600` sur Unix.
- Aucun secret n'est transmis à la WebView au-delà du formulaire de réglages.
- Aucune télémétrie. Hors des outils web, des serveurs MCP et du modèle en ligne que tu as configurés, le seul appel réseau est la recherche d'une nouvelle version sur GitHub (Réglages, Général pour la couper). Il n'envoie aucune donnée de l'utilisateur.

### Plugins

- Un plugin s'installe **désactivé**. L'écran montre les commandes et adresses de ses serveurs MCP ; ses hooks, agents et serveurs de langage ne sont jamais lancés.
- Le téléchargement n'accepte que `https`, sans lien symbolique ni hook Git, avec une limite de taille. Les chemins d'un plugin ne sortent pas de son dossier.
- Une variable attendue par un serveur vient seulement de ce que tu saisis pour ce plugin, jamais de l'environnement de l'ordinateur.
- L'agent lit les fichiers d'un plugin, sans pouvoir les modifier avec ses outils de fichiers ni depuis le bac à sable.
- Un plugin du même nom venant d'ailleurs est refusé tant que le premier n'est pas supprimé.
- Limite : le texte d'une compétence est une consigne pour le modèle, et une mise à jour garde le plugin activé. N'installe que ce qui vient de quelqu'un de confiance.

### Mises à jour

- Le fichier `latest.json` et les installateurs viennent des releases GitHub du projet, en HTTPS.
- Un installateur n'est accepté que signé par la clé du projet, dont la partie publique est dans `tauri.conf.json`. La signature porte aussi la version : une ancienne version, même authentique, ne peut pas être présentée comme nouvelle.
- La clé privée n'est jamais dans le dépôt : elle est chez le mainteneur et dans les secrets GitHub Actions.

## Limites connues

- **Shell = privilèges utilisateur.** Si `run_command` est activé et approuvé, la commande peut tout faire (lire hors workspace, accéder au réseau, lancer un processus). Le confinement ne s'applique qu'aux outils de fichiers.
- **Prompt injection.** Une page web peut demander au modèle d'exécuter une action. Les approbations restent la dernière barrière ; en mode `auto_all`, il n'y en a plus.
- **TOCTOU.** Un attaquant local pouvant modifier l'arborescence entre la validation et l'opération peut contourner le confinement. Ce n'est pas le modèle de menace principal (utilisateur unique).
- **DNS rebinding.** La résolution est vérifiée avant la requête, mais une attaque DNS sophistiquée reste possible ; le résolveur du système n'est pas épinglé.
- **Liens symboliques.** Les opérations de lecture/écriture suivent les liens (comportement POSIX) ; seules les suppressions agissent sur le lien.
- **Fichiers binaires / encodages.** La lecture s'arrête sur les fichiers contenant des octets NUL ; les fichiers non UTF-8 sont lus en lossy.
- **Clés API en clair.** Pas d'intégration trousseau macOS / Windows Credential Manager dans cette version.
- **Applications non signées.** Les builds locaux ne sont ni signés ni notarisés ; Gatekeeper et SmartScreen peuvent avertir.
- **Pas de bac à sable OS.** L'application tourne avec les droits de l'utilisateur, sans sandbox macOS ni AppContainer Windows.
- **Modèle non fiable.** Un petit modèle peut boucler, inventer des chemins ou mal interpréter une demande. Les garde-fous (cache d'appels identiques, répétition de réponse, dernière étape sans outils, nombre d'étapes) limitent les dégâts, mais ne remplacent pas la relecture des approbations.

## Recommandations

1. Garde le mode **Sûr** et un espace de travail dédié.
2. N'active **Tout autoriser** que dans un dossier jetable, sans secret.
3. N'active `run_command` que si tu as besoin de commandes, et relis chaque commande.
4. Ne mets pas de clés API dans un dossier accessible à l'agent.
5. Signe et notarise l'application avant de la distribuer.

## Signaler une vulnérabilité

Ouvre une issue privée ou contacte le mainteneur du dépôt. Merci de ne pas publier de détails exploitables avant correction.
