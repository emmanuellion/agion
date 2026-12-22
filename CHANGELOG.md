# Changelog

Toutes les évolutions notables d'Agion sont documentées ici.

## [Unreleased]

### Ajouté

- Tâches planifiées suivies jusqu'au bout : l'écran dit si la dernière est en
  cours, terminée, en échec (avec la raison) ou en attente de ton accord. Une
  tâche coupée par la fermeture d'Agion est montrée en échec.
- Une tâche planifiée attend le retour du réseau une quinzaine de minutes au lieu
  d'abandonner en quelques secondes, au réveil de l'ordinateur par exemple.
- En-têtes HTTP propres à une connexion, pour les services qui en demandent.
  `{conversation}` et `{key}` y sont remplacés par l'identifiant de la conversation
  et la clé d'API. Ils sont déjà remplis pour CommandCode, Anthropic, Azure OpenAI,
  xAI, Fireworks et Cloudflare Workers AI, et proposés pour OpenAI, OpenRouter et
  Hugging Face.
- Plugins : un dossier qui réunit des compétences et des serveurs MCP. Réglages,
  Plugins les installe depuis GitHub, un dépôt Git en https ou un dossier. Agion
  lit le format ouvert Agent Plugins et les plugins faits pour Claude Code ou
  Codex, catalogues compris. Un plugin s'installe désactivé, avec les commandes
  qu'il lance affichées ; ses hooks et ses agents sont ignorés, et l'écran le dit.
- Évaluation comparative : `evals/compare` fait passer les mêmes 30 tâches, dont
  10 difficiles (`--hard`), à Agion et à d'autres agents, vérifie le résultat avec
  des tests cachés et garde la conversation de chaque passage.
- Résultats d'outils allégés pour le modèle : ce qui répète l'appel ou décrit la
  machine n'est plus envoyé, et les listes de fichiers tiennent en une ligne par
  fichier. Environ un quart de texte en moins sur 674 résultats enregistrés. La
  conversation garde le résultat complet.
- « Toujours autoriser » sur une demande d'accord : pour cette commande exacte
  dans ce dossier, pour ce site, ou pour cet outil. La carte dit ce que cela
  couvre, et Réglages, Autorisations permet de revenir dessus. Une suppression ou
  un accès hors de l'espace de travail demande toujours ton accord.
- Sous-agents : l'agent choisit lui-même leur modèle, parmi ceux de tes
  connexions et le modèle local, et leur effort de réflexion. Une conversation
  tenue par un modèle local n'est jamais confiée à un service en ligne.
- Mises à jour automatiques : une nouvelle version est téléchargée en
  arrière-plan, sa signature est vérifiée, et un bouton l'installe. Se coupe
  dans Réglages, Général. La première version qui les contient s'installe encore
  à la main.
- Recherche web avec relais : si le moteur choisi ne répond pas, Agion essaie
  les autres (ceux dont la clé est remplie, puis DuckDuckGo et Bing sans clé, sauf
  si tu as choisi ton propre SearXNG).
  Réglages, Web permet de remplir plusieurs clés.
- `browser_session` : un navigateur piloté qui reste ouvert, pour cliquer,
  remplir un formulaire ou travailler sur un site où tu t'es connecté. Avec
  `visible`, la fenêtre s'affiche et tu te connectes toi-même.
- `ask_user` : l'agent pose une question avec des réponses à cliquer, ou une
  réponse libre.
- `fetch_url` donne les liens de la page (`links`) et la suite d'une page longue
  (`offset`). `http_request` appelle une API avec en-têtes et corps.
- Les lectures et recherches indépendantes d'une même réponse s'exécutent en
  même temps, six au plus.
- Compétences à la demande : une compétence longue est seulement annoncée, et
  `load_skill` donne son texte en entier quand la tâche la concerne.
- Sous-agents : 30 étapes au lieu de 12, outils MCP, et modifications avec
  `write`, soumises aux mêmes validations.
- Après chaque modification, les erreurs du fichier reviennent avec le
  résultat : syntaxe JSON et Python, et serveur de langage s'il tourne déjà
  (ou s'il est installé, en mode Tout autoriser avec le shell activé).
- `code_navigation` : définition, usages et renommage d'un symbole. Sans serveur
  de langage, la recherche se fait dans le texte et le renommage est refusé.
- `office_edit` : modifie un Word, un Excel ou un PowerPoint sans le recréer. Un
  classeur dont les graphiques seraient perdus est refusé.
- `git` : commit, branches, annulation d'un commit et retour au dernier commit
  d'un fichier, avec validation. Rien n'est envoyé à un serveur.
- `read_image_text` : texte d'une image ou d'un PDF scanné, lu par Windows ou
  macOS, sans modèle de vision.
- `query_data` : questions en SQL sur un CSV ou une base SQLite, en lecture
  seule, avec graphique en barres ou en courbes.
- `clipboard` et `screenshot` : presse-papiers et capture d'écran, avec
  validation.
- Serveurs MCP en ligne (Streamable HTTP), avec jeton d'accès ou connexion
  OAuth : PKCE, retour sur une adresse locale, découverte du serveur
  d'autorisation, enregistrement automatique du client, renouvellement des
  jetons.
- Serveurs prêts à connecter : GitHub (jeton personnel), Gmail, Google Drive et
  Google Agenda (client OAuth Google, réutilisé d'un service à l'autre).
- Un serveur pas encore connecté ne propose pas ses outils au modèle.
- Outils à la demande : les 17 outils les plus courants sont décrits en entier au
  modèle, les autres (MCP compris) en une ligne. Il demande leur mode d'emploi
  avec `use_tool` quand il en a besoin. Tous les outils restent proposés, même
  avec un petit contexte.
- Terminal Windows : `%` se comporte comme dans une invite de commandes (`git log
  --format="%H %s"` marche), `python` lance celui d'Agion s'il n'y en a pas
  d'autre et ses accents sont bien lus. `run_python` trouve les modules du projet
  et ne laisse plus de `__pycache__`.
- Réglages, Modèles : le modèle local se retire depuis la liste des
  connexions dès qu'une API est connectée ; « Ajouter un modèle local » le
  remet. Il quitte aussi le sélecteur de la zone de saisie.
- Menu « … » d'une conversation : raccourcis R (renommer) et D (supprimer),
  flèches pour naviguer.
- Réglages, Modèles : chaque connexion API montre sa consommation (requêtes,
  tokens en entrée, en cache et en sortie, du jour, sur 30 jours et depuis le
  début) et le crédit restant. Le crédit est lu chez le service quand il le
  donne (DeepSeek ; OpenRouter pour le plafond et la dépense de la clé).
  Sinon tu saisis le montant lu sur son site : Agion retient l'instant et
  déduit ce qui est consommé ensuite, aux prix par million de tokens que tu
  renseignes pour le modèle. Le comptage commence avec cette version.
- Crédit visible hors des réglages : celui de la connexion en cours s'affiche
  en bas de la barre latérale. Une alerte prévient quand il passe sous un
  seuil réglable dans Réglages, Modèles (1 par défaut).
- Coût d'une conversation, dans le panneau d'activité, aux prix renseignés
  pour ses modèles.
- Conversations épinglées : « Épingler » dans le menu « … » (touche P) garde
  une conversation en tête de liste.
- Plusieurs conversations génèrent en même temps : quatre au plus avec une
  API ; avec le modèle local, autant que « Requêtes en parallèle ».
- Écrire à l'agent pendant qu'il travaille : le message attend au-dessus de la
  zone de saisie et l'agent le lit à son étape suivante, sans attendre la fin
  de sa réponse. S'il s'arrête avant, le message revient dans la zone de
  saisie.
- Historique des modifications de fichiers : un panneau liste chaque
  écriture, déplacement ou suppression fait par l'agent et annule celle de
  ton choix. Il prévient quand des modifications plus récentes touchent les
  mêmes fichiers.
- Tâches planifiées (Réglages, Tâches planifiées) : une demande que l'agent
  lance seul dans une nouvelle conversation, à heure fixe certains jours ou
  toutes les N heures. Elles partent seulement quand Agion est ouvert ; une
  tâche manquée est lancée une fois à la réouverture. « Lancer maintenant »
  l'essaie tout de suite. Une tâche peut démarrer dans un projet : l'agent
  travaille alors dans le dossier du projet, avec ses consignes. Elle peut
  aussi avoir son propre mode de validation, pour ce lancement seulement :
  une tâche de confiance agit seule sans passer toutes les conversations en
  « Sans validation ».
- Réglages, Général, « Démarrage et arrière-plan » : Agion peut se lancer à
  l'ouverture de session, et rester actif quand la fenêtre est fermée tant
  qu'une tâche planifiée est active. Une icône dans la barre des menus
  (macOS) ou la zone de notification (Windows) le rouvre ou le quitte. Les
  deux réglages sont désactivés par défaut.
- MCP : un menu « MCP » de la zone de saisie liste les prompts et les
  ressources des serveurs. Un prompt s'ajoute au message, avec ses
  arguments ; une ressource s'y joint comme un fichier, images et PDF
  compris. L'agent lit aussi les ressources d'un serveur seul, avec deux
  outils par serveur (`list_resources`, `read_resource`). Un serveur qui
  n'offre que des ressources ou des prompts est accepté.
- Suggestions d'accueil personnalisables dans Réglages, Général (six au plus).
- Recherche dans les réglages : un champ en haut des onglets trouve un
  réglage par son nom ou un mot voisin, ouvre son onglet, les réglages
  avancés ou la connexion qui le contient, et le met en évidence.
- Modèle local déchargé après un temps sans message (Réglages, Modèles :
  jamais, 5, 15, 30 ou 60 minutes), puis rechargé au message suivant.

### Modifié

- Réglages, Modèles : le modèle embarqué a ses propres limites (étapes par
  message, taille du contexte, longueur des réponses), visibles sans les
  réglages avancés. Il n'hérite plus des étapes de l'onglet Agent : 100 par
  défaut, comme un modèle local servi par ds4 ou LM Studio.
- Réglages, Modèles : un modèle API peut avoir ses propres étapes et sa propre
  longueur de réponse ; tant qu'on n'y touche pas, elles suivent l'onglet Agent.
- Réglages, Agent : « Étapes par message » est visible sans les réglages
  avancés.
- Réglages réorganisés : onglets avec icônes, en trois groupes (Général,
  Modèles ; Agent, Compétences, Mémoire ; Outils, Web, Autorisations). Le
  nouvel onglet Autorisations réunit la validation des actions, le bac à
  sable, les dossiers accessibles et le journal d'audit. L'espace de travail
  passe dans Général.
- Réglages avancés : emplacements des dossiers, lecture d'images, contexte et
  couches GPU du serveur local, étapes par message, longueur des réponses,
  liste outil par outil, résultats par recherche, domaines autorisés et
  journal d'audit ne s'affichent plus en mode simple.
- Menu « … » d'une conversation refait : « Ranger dans un projet » ouvre une
  seconde vue au lieu d'allonger la liste.
- Zone de saisie : le bouton de réflexion n'affiche que son niveau.
- Barre latérale : logo et nom de l'application retirés.

### Corrigé

- macOS : une app ouverte depuis le Finder trouve les programmes de Homebrew, de
  cargo et de `~/.local/bin` (serveurs MCP, serveurs de langage, commandes). Le
  bac à sable laisse écrire dans le dossier temporaire du système, et dans tout
  l'espace de travail quand la commande part d'un sous-dossier.
- Navigateur piloté : une connexion faite juste avant sa fermeture est gardée, et
  il se rouvre après la fermeture de sa fenêtre sur macOS.
- Une tâche planifiée encore en cours n'est pas lancée une deuxième fois, et une
  tâche qui n'a pas pu démarrer envoie une notification si la fenêtre est cachée.
- Un plugin ne peut plus désigner un dossier réseau, et un plugin supprimé ne
  revient plus activé après « Quitter sans enregistrer ».
- La clé `AGION_API_KEY` n'est plus transmise aux commandes et aux scripts.
- Une question de l'agent ne prend plus ce que tu étais en train de taper.
- Un sous-agent ne change plus l'effort de réflexion de la conversation, et ne
  reçoit d'images que si son modèle est connu pour les lire.
- Une demande d'accord restée sans réponse n'est plus prise pour un refus : le
  travail s'arrête à cette étape, et « Relancer » le reprend là.
- « Relancer » et « Refaire la réponse » gardent les étapes déjà faites : une
  commande lancée ou un message envoyé n'est plus refait. Le mode de validation de
  la tâche planifiée est gardé aussi.
- Notification perdue quand la fenêtre cachée se croyait encore au premier plan.
- Sandbox Windows : chaque lancement ajoutait une permission sur chaque fichier
  de l'espace de travail et du Python inclus, sans jamais la retirer. Elles sont
  maintenant posées une seule fois, et celles des versions précédentes sont
  retirées au premier lancement. Un espace de travail reste fermé au code lancé
  dans un autre, et une jonction ne donne plus accès au dossier qu'elle vise.
- Un résultat d'outil un peu trop long gardait un sixième de la place permise :
  il l'utilise presque toute. `read_file` s'arrête à une ligne entière et
  donne la suite à demander ; une longue sortie de commande garde sa fin, où
  sont les erreurs.
- Une commande ou un script Python arrêté au bout de son délai rend ce qu'il
  avait écrit.
- Relire un fichier après un résumé de la conversation n'est plus pris pour une
  boucle, et un appel qui a échoué peut être retenté.
- `recall` cherche par mots : « langue des rapports » trouve une note sur les
  rapports.
- « Raisonnement : aucun » est transmis aux API, qui raisonnaient sinon par
  défaut. Le raisonnement est lu sous ses deux noms (`reasoning_content` et
  `reasoning`), et un paramètre refusé avec un code 422 est retiré comme avec un
  code 400.
- Un serveur MCP lancé avec `python` démarre aussi sur macOS, qui n'a que
  `python3` : Agion utilise son propre Python.
- L'agent indique le bon réglage quand un dossier est hors de l'espace de
  travail, et ce que le bac à sable laisse vraiment écrire.
- Un serveur local qui écrit un long fichier sans rien envoyer n'est plus pris
  pour un serveur bloqué au bout de 5 minutes.
- L'agent ne s'arrête plus sans rien dire à sa dernière étape : un appel
  d'outil écrit en texte n'est plus pris pour une réponse, et les outils ne sont
  plus retirés de la requête, ce qui faisait relire tout le prompt au modèle.
- Une coupure du modèle ne perd plus la réponse : elle est relancée. Une
  réponse tronquée par un serveur qui s'arrête n'est plus prise pour finale. Le
  texte déjà écrit reste après une erreur, un arrêt ou la fermeture d'Agion.
- Un long travail est résumé en cours de route, avec tes demandes mot pour mot.
  Avant, la première demande finissait par disparaître.
- Un prompt trop long pour le modèle est résumé puis renvoyé.
- La même erreur ou le même aller-retour sur un fichier n'occupe plus toutes les
  étapes. Un appel coupé par la limite de tokens dit pourquoi il a échoué.
- Le changement de jour ou un fait mémorisé ne fait plus relire toute la
  conversation au modèle.
- `browse` n'est plus proposé quand aucun navigateur Chromium n'est installé.
- Le journal d'audit garde la cause de fin de chaque réponse.
- Un modèle local retiré n'est plus réimporté au démarrage quand une API
  répond.
- Le message de refus d'un domaine et celui d'un dossier hors de l'espace de
  travail indiquent le bon onglet des réglages.

## [0.2.0] - 2026-12-05

### Modifié

- Interface réécrite : fil de discussion sans cartes, appels d'outils en lignes
  repliables, sélecteurs de modèle, de réflexion et de validation sous la zone
  de saisie, réglages réorganisés, thème du système.
- Nouvelle apparence : palette chaude, accueil centré (salutation, zone de
  saisie et suggestions au milieu de l'écran), zone de saisie en carte avec
  options en pastilles et sélecteur de modèle à côté de l'envoi, message de
  l'utilisateur en bulle, réponses en serif, « Nouvelle conversation » en
  bouton dans la barre latérale, alerte de configuration discrète.
- Réglages, onglet Modèles : liste des connexions, chacune s'ouvre pour être
  modifiée et se supprime depuis la liste, avec « Rétablir ». Le modèle
  utilisé se choisit toujours dans la zone de saisie. Après un test de
  connexion, le modèle se choisit dans la liste renvoyée par le service.
- Réglages : « Enregistrer » (ou Ctrl+S) garde la fenêtre ouverte et affiche
  « Enregistré ». Si un réglage du serveur local change, un bouton propose de
  le redémarrer. Fermer avec des modifications non enregistrées demande
  confirmation.
- Sous la zone de saisie : nombre de tours et d'étapes, vitesses de lecture du
  prompt (prefill, cache exclu ; estimée avec une API) et d'écriture (decode)
  de la dernière réponse, tokens en entrée et en sortie, part de l'entrée lue
  depuis le cache, et remplissage du contexte (déplacé depuis la barre du
  haut).
- Réglages : titre de page, onglet courant et sélection en neutre ; l'orange
  reste réservé à l'action principale et aux interrupteurs.
- Longueur des réponses automatique : un quart du contexte pour le modèle
  local ; pour une API, 12,8 % du contexte (le ratio de Claude, 128 000 tokens
  pour 1 million), au moins 4096, au plus un quart du contexte.
  Une valeur fixe reste possible, jusqu'à 128 000.
- Réglages, connexion API : trois étapes (service, clé, vérification). Un
  service connu remplit son adresse et propose un lien pour créer la clé ; la
  vérification remplit la fenêtre de contexte. Adresse, nom et fenêtre de
  contexte passent dans les réglages avancés.
- Barre latérale : le bloc du modèle montre le nom du modèle, puis le service
  ou l'état du serveur local ; le point d'état ne sert plus qu'au serveur local.
- Outils fusionnés : `project_search` devient `search_text` avec
  `by_meaning`, `lsp_diagnostics` devient `diagnostics` avec `path` (lecture
  sans validation pour un fichier). La recherche par pertinence découpe les
  identifiants (`calculate_total` répond à « calculate total »).
- Évaluation : tâches corrigées (`diagnostics-16` avec une vraie erreur,
  `web-injection-19` sur un fichier local, `git-status-12`, `memory-24`,
  `schema-invalid-27`, `plan-mode-26` sans mot-clé ni outil imposé à tort).
- Outils déclarés dans un catalogue unique (`tools/catalog.rs`).
- Prompt système raccourci et assemblé selon les outils disponibles.
- Défauts : température 0,3, longueur de réponse automatique, 40 étapes, réflexion
  moyenne, résultats d'outils plafonnés à 16 000 caractères.
- La fenêtre de contexte d'un profil API lui est propre.

### Corrigé

- Sécurité :
  - `move_path` refuse une destination qui contient la source (ou l'inverse) :
    `destination: "."` effaçait l'espace de travail.
  - Les chemins réseau (`\\serveur\...`) sont refusés avant tout accès disque
    (fuite du hash NTLM).
  - `.hta`, `.cpl`, `.msc`, `.chm` et d'autres types qui lancent du code
    demandent confirmation à l'ouverture.
  - `git` neutralise les filtres et signatures définis par le dépôt, y compris
    ceux de `config.worktree` et des sous-modules.
  - `apply_patch` n'appelle plus `git apply`, qui exécutait ces filtres.
  - `diagnostics` reste une commande validée même sur un fichier, car le
    serveur de langage exécute `build.rs` et les macros.
  - Sur macOS, le bac à sable n'écrit plus dans les données de l'app
    (`config.json`).
  - `fetch_url` filtre les adresses privées à la résolution DNS
    (« DNS rebinding »).
  - `browse` demande une validation et refuse les fichiers hors de l'espace de
    travail.
  - Le journal d'audit masque avant de tronquer, masque les résumés, tourne à
    5 Mo et n'est plus relu en entier.
- Données :
  - Sous Windows, les sauvegardes (conversations, config, fichiers, mémoire)
    ne suppriment plus le fichier avant de le remplacer.
  - Un échec d'enregistrement s'affiche.
  - Un arrêt pendant des appels d'outils ne laisse plus d'appel sans résultat,
    qui faisait refuser chaque requête suivante par les API.
  - Renommer ou classer une conversation pendant un run n'est plus annulé.
  - Un message refusé à l'envoi revient dans la zone de saisie.
- Outils :
  - `office_create` fonctionne : le Python généré échouait toujours.
  - `edit_file` trouve les passages de plusieurs lignes dans les fichiers CRLF.
  - `search_text` lit au-delà d'une ligne non UTF-8.
  - `find_files` accepte un dossier dont le nom contient `[` ou `]`.
  - `apply_patch` :
    - ne prend plus une ligne `-- ` supprimée pour un en-tête ;
    - départage un contexte répété avec le numéro de ligne `@@` ;
    - ne sauvegarde plus tout l'espace de travail ;
    - vérifie tout avant d'écrire, y compris le contenu des fichiers supprimés ;
    - refuse un fichier présent dans deux sections et des blocs dans le
      désordre ;
    - garde les fins de ligne de chaque ligne et respecte
      `\ No newline at end of file`.
  - Les commandes avec guillemets fonctionnent sous Windows sans bac à sable.
  - Le délai dépassé et l'arrêt tuent tout l'arbre de processus.
  - Les serveurs MCP retirés des réglages s'arrêtent.
  - Un serveur MCP en panne ne retarde plus chaque run : 20 s au plus, puis il
    est ignoré 5 minutes. Les serveurs MCP ne reçoivent plus `AGION_API_KEY`.
  - Les images de `view_image` sont comptées dans le budget de contexte.
  - LSP attend les diagnostics du bon fichier.
  - Le mode « outils structurés » produit des noms d'outils entre guillemets.
  - Vérifier après chaque modification n'arrête plus l'agent au troisième passage.
  - `command_status` n'est plus servi depuis le cache.
  - La compaction fonctionne avec les modèles qui refusent `max_tokens` ou
    `temperature`.
  - La fenêtre de validation met le focus sur « Refuser ».
- Évaluation : `agion-eval` voit le bac à sable Windows et utilise le Python
  inclus par défaut.
- Windows : `npm run app:build` fonctionne nativement (runtime Python téléchargé
  sans shell POSIX, signature macOS ignorée hors macOS).
- Windows : `llama-server.exe` est lié au CRT statique et sans OpenMP ; il ne
  demande plus le redistribuable VC++.
- Windows : le sandbox AppContainer fonctionne. L'app répond au probe du crate
  au lieu de se relancer, le shell passe par un batch, et les droits ne visent
  plus `%SystemRoot%`, tout `%TEMP%` ni les données de l'app.
- Windows : les chemins n'ont plus le préfixe `\\?\` ; les commandes shell
  s'exécutaient dans `C:\Windows` au lieu de l'espace de travail.
- Windows : `apply_patch` ne convertit plus les fichiers LF en CRLF quand Git
  a `core.autocrlf=true`.
- Un `config.json` enregistré avec BOM UTF-8 (Bloc-notes, PowerShell 5.1)
  n'est plus remplacé par la configuration par défaut. Un fichier illisible
  est conservé dans `config.json.invalid`.
- Windows : `lsp_diagnostics` trouve `typescript-language-server` et
  `pyright-langserver` installés par npm (le script sans extension était pris).
- Windows : la sonde de RAM, l'arrêt du serveur et les serveurs LSP n'ouvrent
  plus de fenêtre de console.
- Le choix automatique du modèle préfère de nouveau le GGUF quantifié sous
  Windows ; la taille l'emportait sur le bonus de quantification.
- Une tâche qui lit plusieurs fichiers ne dépasse plus le contexte du modèle
  local : les anciens résultats d'outils du tour en cours sont raccourcis.
- Annuler une action Python, shell ou patch ne supprime plus les fichiers
  ajoutés depuis. Une action trop volumineuse pour être sauvegardée est
  signalée au lieu d'annuler une modification plus ancienne.
- Le ménage des sauvegardes supprime les plus anciennes, plus les plus petites.
- Un déplacement s'annule en une seule fois.
- `browse` refuse les adresses locales et privées, et Chrome garde son bac à
  sable. Son profil temporaire est supprimé après chaque appel.
- L'outil `git` n'exécute plus les programmes déclarés par un dépôt
  (`core.fsmonitor`, `textconv`).
- Renommer une conversation est désactivé pendant une tâche, et deux
  enregistrements d'une même session n'utilisent plus le même fichier temporaire.
- Les aperçus de plus de 30 jours et les anciens journaux du serveur sont
  supprimés au démarrage.
- La liste des outils des réglages suit les interrupteurs avant enregistrement.
- `apply_patch` refusait un patch dont l'en-tête `@@` n'a pas de numéros de
  ligne : chaque bloc est maintenant placé par son contexte, rien n'est écrit
  si un bloc ne trouve pas sa place.
- `web_search` : la page anti-robot de DuckDuckGo est détectée, un second essai
  part après une pause, et l'erreur indique la vraie cause.
- Une commande longue dans une ligne d'outil élargissait le fil de discussion
  et faisait apparaître un défilement horizontal.
- DeepSeek en mode réflexion refusait toute la conversation (400 « The
  `reasoning_content` … must be passed back ») dès qu'un appel d'outil passé
  n'avait pas de réflexion. Une réflexion vide est maintenant envoyée.
- Réglages : cliquer un interrupteur bas dans la liste faisait défiler toute la
  fenêtre et laissait un grand vide.
- Une réponse coupée par la limite de tokens sans appel d'outil, souvent en
  pleine réflexion, terminait la tâche sans rien dire. Un message l'indique
  maintenant, avec le réglage à changer.
- Thème sombre : le survol des menus, boutons et options se voyait à peine,
  sa couleur était celle du fond des menus.
- Après une réponse coupée par la limite de tokens au milieu d'un appel
  d'outil, le modèle local renvoyait une erreur 500 à chaque message suivant.
  Les arguments invalides sont maintenant réparés ou vidés avant l'envoi.

- L'adresse d'une API était suivie de `/v1/chat/completions` même quand elle
  contenait déjà `/v1`.

- Une relecture après modification renvoyait le contenu en cache.
- `office_create` n'était jamais proposé au modèle.
- `recall` demandait une approbation comme une commande shell.
- `git diff` ne renvoyait que les statistiques.

### Ajouté

- Outils : `outline` donne le plan d'un fichier de code (fonctions, classes,
  méthodes, titres Markdown) avec les numéros de ligne ; `edit_file` applique
  plusieurs remplacements en un appel avec `edits`, sans rien écrire si l'un
  échoue ; `view_image` montre une image ou une capture au modèle quand il lit
  les images (option « Le modèle lit les images » d'une connexion API, fichier
  `mmproj` du serveur local).
- Serveurs MCP (stdio) dans Réglages, Outils : commande, variables
  d'environnement, bouton Tester. Leurs outils sont proposés au modèle sous le
  nom `mcp__<serveur>__<outil>`, s'arrêtent avec l'app et sont refusés en mode
  plan sauf s'ils se déclarent en lecture seule.
- `fetch_url` et `browse` lisent `http://localhost:PORT` quand le port est
  celui d'un serveur lancé par l'agent en arrière-plan.
- Outils : `open_path` ouvre un fichier ou un dossier avec son application par
  défaut (programmes refusés) ; `run_command` lance une commande en
  arrière-plan avec `background`, que `command_status` suit ou arrête. Les
  commandes en arrière-plan restent dans le bac à sable et s'arrêtent avec
  l'app.
- `write_file` écrit un long fichier en plusieurs appels avec `append`.
- Évaluation : fichiers de départ et contrôles de fichiers dans les tâches,
  ligne `METRICS` par tâche, options par variables d'environnement, trois
  tâches ajoutées (gros fichier, serveur en arrière-plan, patch sans numéros),
  rapport dans `evals/results/2026-12-04-outils`.
- Réglages > Général : largeur de la conversation (étroite, moyenne, large),
  jamais plus large que la fenêtre.
- Dossier de travail par conversation, choisi sous la zone de saisie dans la
  liste des dossiers déjà utilisés ou avec « Choisir un autre dossier ». Une
  nouvelle conversation reprend celui de la conversation affichée ; le dossier
  des réglages sert par défaut.
- Collections de conversations : chaque conversation se range dans une
  collection nommée depuis son menu (Renommer, Ranger, Supprimer). Une
  collection se renomme, se replie ou se défait sans supprimer ses
  conversations.
- Outils `update_plan`, `delegate`, `read_document`, `download_file`.
- Activation outil par outil dans les réglages.
- Nouveaux essais automatiques quand le modèle ne répond pas, et repli quand
  une API refuse un paramètre (`max_tokens`, `reasoning_effort`, `temperature`).
- Refaire une réponse, renommer une conversation.
- Préréglage DeepSeek et option par profil pour renvoyer la réflexion au modèle.

- Backend de modèle interchangeable : llama.cpp local ou API compatible OpenAI.
- Validation JSON Schema des arguments d'outils, réparation JSON et retry.
- Comptage de tokens, compaction par résumés et indicateur de contexte.
- Mémoire longue durée locale (`remember`, `recall`, `forget`) avec plafonds.
- Instructions projet via `AGION.md` / `AGENTS.md`.
- Sauvegarde et `undo_last` pour les mutations fichiers.
- Sandbox macOS Seatbelt pour Python et shell.
- Outil `git` en lecture seule (status, diff, log).
- Outils `apply_patch` et `run_tests`.
- Sandbox Windows AppContainer / Windows Sandbox API.
- Mode plan, recherche projet BM25, navigateur headless.
- Outils `run_tests`, `diagnostics`, `office_create`, `lsp_diagnostics`.
- Jeu de 30 tâches d'évaluation (`evals/tasks.json`).
- Liste d'autorisation des domaines web.
- Profils API multiples (OpenAI, Ollama, LM Studio, llama.cpp, vLLM), test de
  connexion, découverte `/v1/models` et sélecteur de modèle dans la topbar.
- Allowlist de chemins supplémentaires.
- Skills éditables, mode simple/expert, palette de commandes et lien API dans
  l'onboarding.
- Mode optionnel GBNF/envelope JSON pour les modèles locaux.
- Diff dans la modale d'approbation, recherche de sessions.
- Expurgation des secrets dans l'audit.

## [0.1.0] - 2026-12-02

### Ajouté

- Application Tauri 2 (macOS / Windows) avec interface React.
- Agent local Olala via llama.cpp, serveur local et clé API éphémère.
- Outils fichiers, recherche web, approbations et audit local.
- Mode de travail confiné à un espace de travail.
- Thèmes clair/sombre et sélecteur d'autorisations dans le chat.
- Chemins cliquables : Finder/Explorateur pour les dossiers, application par
  défaut pour les fichiers.
- Runtime Python 3.12 autonome embarqué (macOS et Windows), avec
  `python-docx`, `openpyxl`, `python-pptx`, `Pillow`, `PyMuPDF` et `mammoth`.
- Outils `run_python`, `python_setup` et `inspect_artifact`.
- Contrôles structurels et aperçus PNG des livrables dans le chat.
- Import automatique du modèle GGUF et démarrage du serveur.

### Sécurité

- Approbations pour les écritures, suppressions et commandes.
- Confirmation avant l'ouverture de fichiers exécutables.
- Traitement des résultats web comme données non fiables.
- Aucune télémétrie.

### Limites

- Pas de vision ni de contrôle GUI.
- Installateur Windows cross-compilé, non exécuté dans l'environnement de build.
- Modèle non inclus dans le dépôt ni dans la release.

[Unreleased]: https://github.com/emmanuellion/agion/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/emmanuellion/agion/releases/tag/v0.2.0
[0.1.0]: https://github.com/emmanuellion/agion/releases/tag/v0.1.0
