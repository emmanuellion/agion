# Sécurité d'Agion

Cette page décrit ce qu'Agion fait pour protéger ton ordinateur, et ses limites. Elle suit le code de la branche où elle se trouve. À lire avant de laisser un modèle agir seul.

## Modèle de confiance

Agion relie quatre acteurs :

1. **L'utilisateur** : décide du dossier de travail, des validations et des réglages.
2. **Le modèle**, local ou en ligne, et l'agent de l'ordinateur qui le porte (Claude Code, Codex et les autres) : ils écrivent du texte et demandent des actions ; ils ne sont pas dignes de confiance.
3. **Les contenus lus** : pages web, résultats de recherche, fichiers d'un projet, réponses d'un serveur MCP ; hostiles par défaut (prompt injection).
4. **Le système** : fichiers, processus, réseau local de l'utilisateur.

Toutes les actions passent par le backend Rust, jamais directement par la WebView.

## Contrôles implémentés

### Confinement des fichiers

`PathGuard` (src-tauri/src/security.rs) :

- expansion de `~`, résolution relative dans l'espace de travail ;
- canonicalisation de l'ancêtre existant, puis ré-attachement du suffixe ;
- refus des liens symboliques cassés ;
- en « Mode restreint » seulement, désactivé par défaut : refus des chemins hors espace de travail ;
- comparaison insensible à la casse sous Windows ;
- refus de supprimer la racine de l'espace de travail, la racine système ou le dossier personnel ;
- suppression d'un lien symbolique = suppression du lien, pas de sa cible.

### Approbations

Trois modes. Le mode par défaut, « Valider les modifications », demande un accord là où il y a quelque chose à décider, et dit pourquoi.

| Action | Tout valider | Valider les modifications (défaut) | Sans validation |
|---|---|---|---|
| Lire un fichier, chercher | demande | seul | seul |
| Lire un fichier qui contient d'habitude des clés (`.env`, `~/.ssh`…) | demande | **demande** | seul |
| Recherche et lecture web | demande | seul, mais **demande** pour une nouvelle adresse si la conversation a lu des clés | seul |
| Écrire, déplacer, créer | demande | **demande** | seul |
| Commande qui ne fait que lire (`git log`, `ls`) | demande | seul | seul |
| Tests, types et build du projet | demande | seul **si le bac à sable les retient**, sinon **demande** | seul |
| Autre commande, Python | demande | **demande** | seul |
| Suppression | demande | **demande à chaque fois** | seul |

Une commande qu'Agion ne sait pas lire en entier demande toujours. Un accord vaut pour **un seul appel**, sauf « Toujours autoriser », qui enregistre une règle dans `config.json` :

- une commande : son genre (`npm install`) dans ce dossier quand Agion l'a lue en entier, sinon son texte exact ;
- une requête ou une page : la méthode ou l'action, et l'origine exacte (schéma, domaine, port) ;
- un fichier de clés, ou hors du projet : ce fichier seulement ;
- un autre outil : ses actions du même genre dans le projet.

Aucune règle durable n'est proposée pour une suppression ni pour un appel qui contient une clé. Les règles ne servent que dans le mode par défaut, tâches planifiées et sous-agents compris. Une demande reste ouverte jusqu'à la réponse, et s'annule si l'utilisateur arrête l'agent. Seule celle d'une tâche planifiée expire, après une heure : la tâche s'arrête alors sans avoir agi.

### Bac à sable

Il retient ce que l'agent d'Agion lance : commandes, Python et hooks.

| | macOS | Windows | Linux |
|---|---|---|---|
| Technique | Seatbelt | AppContainer | aucun |
| Au départ | actif | coupé | |

- Réseau coupé. Écriture limitée au dossier de travail, aux dossiers temporaires et aux caches des outils de build.
- Hors du bac à sable : les serveurs MCP, les sites lancés par l'agent, le terminal, l'aperçu dans le navigateur et la fenêtre d'Agion elle-même.
- **Claude Code, Codex et les autres agents de l'ordinateur ne sont pas dans ce bac à sable.** Sur macOS, un réglage de « Dossiers et autorisations », actif au départ, demande à Claude Code et à Codex d'utiliser le leur : leurs commandes n'écrivent alors que dans le dossier de travail et les dossiers temporaires. En sortir demande un accord à chaque fois, et c'est refusé en mode « Sans validation ». Command Code, Gemini CLI, OpenCode et Cursor n'en ont pas.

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

### Import du modèle local

Un fichier `.gguf` trouvé à côté de l'installateur est relié (ou copié si le volume diffère) dans les données d'Agion. Les poids Olala ne sont pas dans le dépôt : leur redistribution suit leur propre licence.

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

- Les clés des providers, de la recherche web, du téléphone et des serveurs MCP sont chiffrées dans les fichiers d'Agion.
  - macOS : AES-256-GCM, avec une clé tirée au hasard et gardée dans `vault.key`, un fichier du dossier de données que seul l'utilisateur peut lire (`0600`). Elle n'est pas dans le trousseau : sans certificat d'éditeur, macOS redemandait le mot de passe du Mac après chaque version.
  - Windows : DPAPI, lié à la session Windows de l'utilisateur.
  - Linux, et version de développement sur tous les systèmes : en clair, dans un fichier que seul l'utilisateur peut lire (`0600`).
- Si une clé ne peut pas être ouverte, elle reste chiffrée, la requête ne part pas et Agion le dit.
- Limite : un programme lancé avec tes droits peut ouvrir ces clés : sur macOS il lui suffit de lire `vault.key`. Le chiffrement protège une copie ou un envoi par erreur de `config.json` seul, pas une copie du dossier de données entier, ni un ordinateur déjà compromis.
- Une ancienne copie de `config.json`, d'avant le chiffrement, peut rester dans tes sauvegardes : change les clés qui comptent.
- Aucun secret n'est transmis à la WebView au-delà du formulaire de réglages.
- Discord (Réglages, Général), coupé au départ : Agion parle à l'application Discord de l'ordinateur, qui publie sur ton profil qu'il est ouvert, si l'agent travaille et, seulement si tu le demandes, le nom du dossier du projet.
- Aucune télémétrie. Hors des outils web, des serveurs MCP et du modèle en ligne que tu as configurés, le seul appel réseau est la recherche d'une nouvelle version sur GitHub (Réglages, Général pour la couper). Il n'envoie aucune donnée de l'utilisateur.

### Hooks

- Seules les commandes saisies dans les réglages sont lancées, jamais celles d'un plugin ou d'un fichier du projet.
- Elles tournent sans accord, même si le shell de l'agent est désactivé, et dans le bac à sable quand il est actif. Un hook qui lance les tests ou les scripts du projet exécute donc du code que l'agent a pu écrire.
- Un hook « Avant une action » passe avant la demande d'accord. S'il échoue, l'action n'a pas lieu, même en mode « Sans validation ».

### Téléphone

- Désactivé par défaut. Une fois activé, Agion écoute sur le port 18790 de toutes les interfaces du réseau.
- Tout demande un secret, donné par le QR code. Qui a le lien lit les conversations, écrit à l'agent et valide ses actions. « Changer le lien » coupe les anciens accès.
- Limite : la page est en HTTP, sans chiffrement. À réserver à un réseau de confiance, jamais un Wi-Fi public.

### Souris et clavier

- Désactivé par défaut. L'agent agit alors avec les droits de l'utilisateur dans tous ses programmes ; ni le bac à sable ni le « Mode restreint » ne l'arrêtent.
- L'image de l'écran part au provider du model en ligne, avec tout ce qui y est affiché.

### Terminal

- C'est celui de l'utilisateur : il a ses droits, sans accord ni bac à sable. L'agent n'a aucun tool pour y lire ou y écrire.
- La clé d'API passée à Agion par l'environnement (`AGION_API_KEY`) en est retirée.
- La branche git affichée vient de commandes en lecture seule. Avec le bac à sable actif, les fichiers à commiter ne sont pas comptés : `git status` peut lancer des programmes choisis par le dépôt.

### Plugins

- Un plugin s'installe **désactivé**. L'écran montre les commandes et adresses de ses serveurs MCP ; ses hooks, agents et serveurs de langage ne sont jamais lancés.
- Le téléchargement n'accepte que `https`, sans lien symbolique ni hook Git, avec une limite de taille. Les chemins d'un plugin ne sortent pas de son dossier.
- Une variable attendue par un serveur vient seulement de ce que tu saisis pour ce plugin, jamais de l'environnement de l'ordinateur.
- L'agent lit les fichiers d'un plugin, sans pouvoir les modifier avec ses outils de fichiers ni depuis le bac à sable.
- Un plugin du même nom venant d'ailleurs est refusé tant que le premier n'est pas supprimé.
- Limite : le texte d'un skill est une consigne pour le modèle, et une mise à jour garde le plugin activé. N'installe que ce qui vient de quelqu'un de confiance.

### Mises à jour

- Le fichier `latest.json` et les installateurs viennent des releases GitHub du projet, en HTTPS.
- Un installateur n'est accepté que signé par la clé du projet, dont la partie publique est dans `tauri.conf.json`. La signature porte aussi la version : une ancienne version, même authentique, ne peut pas être présentée comme nouvelle.
- La clé privée n'est jamais dans le dépôt : elle est chez le mainteneur et dans les secrets GitHub Actions.

## Limites connues

- **Shell = privilèges utilisateur.** Hors du bac à sable, une commande approuvée peut tout faire (lire hors du dossier, accéder au réseau, lancer un processus). Le « Mode restreint » ne s'applique qu'aux outils de fichiers.
- **Prompt injection.** Une page web peut demander au modèle d'exécuter une action. Les approbations restent la dernière barrière ; en mode « Sans validation », il n'y en a plus.
- **TOCTOU.** Un attaquant local pouvant modifier l'arborescence entre la validation et l'opération peut contourner le confinement. Ce n'est pas le modèle de menace principal (utilisateur unique).
- **DNS rebinding.** La résolution est vérifiée avant la requête, mais une attaque DNS sophistiquée reste possible ; le résolveur du système n'est pas épinglé.
- **Liens symboliques.** Les opérations de lecture/écriture suivent les liens (comportement POSIX) ; seules les suppressions agissent sur le lien.
- **Fichiers binaires / encodages.** La lecture s'arrête sur les fichiers contenant des octets NUL ; les fichiers non UTF-8 sont lus en lossy.
- **Fichiers de clés reconnus à leur nom.** `cat *` peut en ouvrir un sans que son nom apparaisse ; la forme d'une clé dans le résultat est alors remarquée après coup, pas avant.
- **Applications non signées.** Les installateurs n'ont pas de certificat d'éditeur : Gatekeeper et SmartScreen avertissent.
- **Bac à sable partiel.** Il limite l'écriture et le réseau, pas la lecture : une commande retenue peut lire tes fichiers. Il ne couvre ni la fenêtre d'Agion, ni les serveurs MCP, ni, sauf réglage, les agents de l'ordinateur.
- **Modèle non fiable.** Un petit modèle peut boucler, inventer des chemins ou mal interpréter une demande. Les garde-fous (cache d'appels identiques, répétition de réponse, dernière étape sans outils, nombre d'étapes) limitent les dégâts, mais ne remplacent pas la relecture des approbations.

## Recommandations

1. Garde **Valider les modifications**, et active le **Mode restreint** si l'ordinateur contient des fichiers que le modèle ne doit pas lire.
2. Réserve **Sans validation** à un dossier que tu peux perdre, avec le bac à sable, sur un ordinateur sans secret.
3. Lis la raison affichée dans chaque demande : c'est elle qui dit ce qui sort de l'ordinaire.
4. Utilise des clés d'API dédiées à Agion, avec un plafond de dépense chez le provider.

## Signaler une vulnérabilité

Sur GitHub, onglet **Security**, bouton **Report a vulnerability** : le message reste privé. S'il n'est pas proposé, ouvre une issue qui demande un contact, sans donner de détail exploitable.
