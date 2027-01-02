# Changelog

Toutes les évolutions notables d'Agion sont documentées ici.

## [Unreleased]

### Ajouté

- `@` dans le message propose aussi les autres conversations, même anciennes, celles du projet en
  premier. L'agent reçoit le titre et lit le reste s'il en a besoin.
- « Citer ailleurs », sous un message : le message, ou le passage sélectionné, est cité dans une autre
  conversation ou dans une nouvelle.
- Ce qui vient d'une autre conversation est une étiquette au-dessus du message : un clic ouvre la
  conversation, au message cité.

### Modifié

- Le serveur des conversations se prépare en une ligne, sans rien télécharger avant : Réglages >
  Serveur la donne avec la clé de l'ordinateur dedans. Le script finit par ce qu'il faut recopier
  dans Agion, en français ou en anglais.
- Réglages > Serveur : le pont est replié tant qu'il n'est pas configuré, et ne demande conversation,
  durée et phrase de passe qu'une fois la clé trouvée.
- Ce qui passe entre deux conversations tient sur une ligne, comme une action, avec un bord en
  pointillés et le nom de l'autre conversation. Un clic montre le message et les fichiers en commun.

## [0.11.0] - 2027-01-01

### Ajouté

- Réglages > Serveur : les conversations, leurs pièces jointes et leurs images sont gardées sur un
  serveur, et se continuent depuis un autre ordinateur. Un seul écrit à la fois ; si deux ont écrit
  hors ligne, les deux versions restent. Une conversation supprimée reste 30 jours dans la corbeille.
  La page montre aussi la place prise, au total et par conversation.
- Un pont vers le serveur, fermé de base : ouvert pour une conversation et une durée, il reste visible
  en haut de l'écran et se ferme en un clic.
- Une longue conversation venue d'un autre ordinateur propose d'être compactée avant le premier
  message, avec les tokens de chaque choix.

### Modifié

- Les bancs d'essai du serveur sont dans un projet à part.

### Corrigé

- Un message en attente n'est plus perdu quand Agion s'arrête brutalement.
- Un dossier de projet absent de cet ordinateur est dit avant l'envoi.

## [0.10.1] - 2027-01-01

### Modifié

- Un clic sur une image de la conversation l'affiche en grand au premier plan, sur fond assombri, au
  lieu d'ouvrir le panneau de droite. Échap ou un clic à côté la referme.

## [0.10.0] - 2027-01-01

### Ajouté

- Quand des conversations se parlent ou se vérifient, l'échange se dessine entre les deux : trait
  plein pour un message, pointillé pour une vérification, et un point qui voyage tant que la réponse
  est attendue. Les fichiers changés des deux côtés sont nommés, et un clic ouvre l'autre
  conversation.

## [0.9.0] - 2027-01-01

### Ajouté

- « Citer », sous chaque message, le joint au prochain, ou seulement le passage sélectionné. Un clic
  sur une citation envoyée ramène au message d'origine.
- Une image de la conversation s'enregistre dans le dossier de son choix : par le bouton posé sur
  elle, par un clic droit, ou depuis son aperçu. Le clic droit permet aussi de la copier.

## [0.8.1] - 2027-01-01

### Corrigé

- Les models Claude, entre autres, répondent aussi chez OpenCode sans abonnement Go : l'adresse du
  service ne servait que les autres formats.

## [0.8.0] - 2027-01-01

### Ajouté

- Les models qui ne parlent que le format Responses (Grok, GPT, Muse Ember et Subq chez OpenCode)
  s'utilisent comme les autres, au lieu d'être cachés.
- La page d'un provider nomme les models absents de la liste et dit pourquoi, et montre celui des
  nouvelles conversations.
- Un filtre « Autorisés » à côté de la recherche des models, dans Providers et dans Subagents.

### Modifié

- Providers et Subagents montrent les models de la même façon : toute la ligne se clique, et la
  liste est plus haute.

### Corrigé

- Une recherche ouvre toujours les groupes où elle trouve quelque chose, même refermés avant, et dit
  combien. Aussi dans les pages des outils et des règles.
- Chercher une partie du nom d'un service ne ramène plus tous ses models.
- Un choix fait pour les subagents reste quand la liste du service s'allonge.
- Deux clics rapides comptent tous les deux.
- La taille de contexte d'un model n'est enregistrée qu'une fois tapée en entier.
- Changer le service d'une connexion n'y laisse plus les choix faits pour l'ancien.
- Une liste lue dans Providers sert aussitôt dans Subagents, qui dit quand il en manque une.

## [0.7.0] - 2027-01-01

### Ajouté

- Un sous-agent dont le service est épuisé (plan de la semaine, crédit vide) continue avec le même
  model chez un autre provider autorisé, depuis sa dernière étape. Le service épuisé est laissé de
  côté jusqu'à son retour, avec un nouvel essai au plus toutes les heures. Si le model n'existe pas
  ailleurs, l'agent reçoit la liste de ceux qui restent.
- OpenCode et son abonnement OpenCode Go dans la liste des services.

### Corrigé

- Un plan épuisé n'est plus redemandé cinq fois avant d'échouer.
- Les models d'OpenCode qu'Agion ne sait pas appeler ne sont plus proposés, et la taille de contexte
  des autres est lue.

### Retiré

- L'accès à Agion depuis un téléphone : la page, son QR code et ses réglages. Les réglages
  enregistrés avant se chargent toujours, et le secret du lien en disparaît.

## [0.6.0] - 2027-01-01

### Corrigé

- Un long message qui défile dans la zone de saisie ne passe plus derrière la ligne du model et du projet.
- Une image sortie du contexte peut être regardée à nouveau : Agion le conseillait à l'agent, puis
  le comptait comme une boucle et arrêtait ses outils.
- Sur Linux sans `tesseract`, l'agent ne se voit plus proposer de lire le texte d'une image.

- Un agent qui relance deux commandes en alternance, avec toujours les mêmes sorties, est arrêté :
  seule la répétition d'une même commande était vue, et il pouvait tourner jusqu'à la limite.
- Un model qui tourne en rond, dans sa réflexion, sa réponse ou un appel d'outil, est arrêté en une à
  deux minutes le plus souvent, au lieu de répéter les mêmes passages jusqu'à la limite de tokens
  (6 à 9 minutes). Il est relancé avec un effort plus bas, deux fois au plus, et sa boucle ne repart
  pas dans le contexte. Avec tous les modèles.

### Ajouté

- Une citation dans une réponse, comme le prompt que rend `/approfondir-prompt`, a un bouton qui copie
  tout son texte en Markdown. Il reste visible pendant que tu la fais défiler, sans en sortir.
- Un skill s'appelle aussi au milieu d'un message : `/` après une espace propose les skills, et le
  premier nommé est coloré et transmis avec toute la demande. Un chemin n'appelle rien.
- Un message qui appelle un skill le montre une fois envoyé : son `/nom` reste en couleur, et une ligne
  dit quel skill l'agent a reçu. Avec Claude Code, rien ne le disait. Pour les nouveaux messages.
- Page d'un provider : « Tester la connexion » fait répondre le model, ce qui vérifie aussi la clé, et
  « Rafraîchir la liste » relit les models, jusque dans le sélecteur de la zone de saisie.
- Un `/skill` reconnu change de couleur dans la zone de saisie : il sera appelé à l'envoi. Sans
  couleur, son nom n'est que du texte.
- Garder le cache pendant une pause : la flamme à côté du model, à activer par conversation. Agion
  fait relire la conversation juste avant que le service l'oublie (toutes les 55 minutes avec
  Claude Code, toutes les 4 minutes par API), pendant 4 heures au plus après ton dernier message.
- Bilan d'usage dans les Réglages : tokens et coût par jour, par projet et par model sur 7, 30 ou
  90 jours, ce que le cache a fait économiser, et si la flamme vaut le coup. Le projet n'est connu
  que pour les appels faits à partir de cette version.
- Agion peut apparaître comme activité sur ton profil Discord (Réglages, Général). Coupé au départ.
  Tu choisis s'il dit que l'agent travaille, et s'il montre le nom du projet.
- Après un long travail, Agion compare la réponse à la demande et renvoie l'agent, une fois, compléter
  ce qui manque. Avec tous les modèles en ligne ; se coupe dans Réglages, Agent, Vérification.

### Modifié

- Auto-compact à 300 000 tokens par défaut, au lieu de 200 000. Un réglage déjà enregistré ne change pas.
- Un agent qui répète un appel est prévenu, et ne perd ses outils qu'après 4 étapes de suite sans
  rien de nouveau. Relancer une commande dont la sortie change, ou qui attend, n'est plus une boucle.
- Dès la première étape sans rien de nouveau, l'agent est invité à changer de piste ou à répondre
  avec ce qu'il a. S'il doit conclure, sa réponse reprend tout ce qu'il a établi.
- L'agent écrit tôt une première version du fichier demandé, puis l'améliore. Il ne fige plus les
  valeurs de l'exemple fourni, et essaie son programme sur d'autres cas.
- L'agent ne défait plus son propre travail en faisant le ménage : il enlève ses essais, mais laisse
  en place le résultat demandé et ce dont il a besoin pour marcher.
- L'agent relit la demande avant de répondre, traite chacun de ses points et recopie les preuves
  utiles. Il suit le code jusqu'aux fonctions en cause et essaie un autre moyen avant de renoncer.
- Une commande prévue pour plus de 5 minutes part en arrière-plan au lieu d'être refusée. Une
  commande arrêtée par son délai dit à l'agent comment lui donner plus de temps.

## [0.5.6] - 2026-12-31

### Corrigé

- Une image regardée par l'agent s'affiche dans la conversation au lieu de « Aperçu indisponible »,
  dans les conversations passées aussi, et s'ouvre en grand.
- Une image lue par Claude Code s'affiche aussi, au lieu du texte « [image] ».

## [0.5.5] - 2026-12-31

### Corrigé

- Un skill que tu crées est activé tout de suite, et s'appelle par son nom : « build-and-replace »
  répond à `/build-and-replace`. Ceux créés avant aussi.
- Un skill créé ou activé pendant que l'agent travaille répond dans la conversation en cours.

## [0.5.4] - 2026-12-31

### Modifié

- Les réglages sont plus clairs : une ligne par réglage, son nom et son explication à gauche, son
  contrôle à droite. Le titre et la croix ont leur barre, et les boutons d'enregistrement
  n'apparaissent que s'il y a quelque chose à enregistrer.
- Les listes de choix ne sont plus celles du système : elles s'ouvrent sous leur case, avec une
  recherche quand elles sont longues.

## [0.5.3] - 2026-12-31

### Modifié

- Fermer le terminal n'arrête plus rien : le site lancé par l'agent continue. Un bouton à part arrête
  ce qui tourne dans l'onglet affiché.
- Le bouton des pull requests quitte la barre du haut. Elles restent dans la palette de commandes.

## [0.5.2] - 2026-12-30

### Corrigé

- Le terminal ne s'ouvre plus tout seul quand l'agent lance un site : il soulevait le champ d'écriture
  et restait vide une fois le site arrêté. La sortie du site reste dans un onglet du terminal.
- L'aperçu d'un site arrêté le dit, au lieu de rester blanc.

## [0.5.1] - 2026-12-30

### Modifié

- Dans « Tâches planifiées », le model, l'effort et la validation se choisissent dans les mêmes menus
  que dans une conversation, avec la recherche et les derniers models. « Comme mes réglages » reste en
  tête de liste.

## [0.5.0] - 2026-12-30

### Ajouté

- Agion sur un serveur Linux, sans fenêtre : les tâches planifiées partent même quand ton ordinateur
  est éteint. Il redémarre tout seul, s'ouvre dans ton navigateur par SSH ou Tailscale avec une clé
  d'accès, et n'est jamais ouvert sur internet. Installation dans `docs/SERVEUR.md`.
- Chaque tâche planifiée peut avoir son propre model et son effort. Sans choix, elle suit les réglages.
- Sous Linux, les commandes de l'agent tournent dans une sandbox et les API keys sont chiffrées.
- Un skill chargé par Claude Code s'affiche avec son nom, au lieu de « Skill ».
- Au premier lancement, Agion propose l'agent déjà connecté sur l'ordinateur (Claude Code, Codex…),
  une API key, vérifiée avant de commencer, ou un model local à télécharger : Qwen3.5 4B (2,6 Go) ou
  9B (5,3 Go), selon la mémoire.
- Agion reste actif sans sa fenêtre quand le téléphone est relié, même sans tâche planifiée. Un
  ordinateur qui reste allumé peut ainsi travailler pour toi.
- Construction pour les Mac Intel, à partir de la prochaine version.
- Les panneaux de droite se redimensionnent en glissant leur bordure, et l'arborescence à côté d'un
  fichier aussi. La largeur est gardée ; un double-clic remet celle d'origine.
- Désinstaller Agion sur macOS, depuis « Stockage » ou avec `npm run app:uninstall` : en gardant ses
  données ou en supprimant tout, toujours par la Corbeille. `npm run app:install` installe la version
  compilée à la place de l'ancienne.
- Un clic sur une pièce jointe, avant l'envoi, la montre en grand : image, vidéo, son, PDF ou texte.
  Les autres fichiers s'ouvrent avec leur application.
- Dicter sans le model ou sans l'accès au micro, ou faire lire une réponse sans voix installée, ouvre
  une fenêtre qui mène au bon réglage. Il explique quoi faire et ouvre la page du système.
- « Autorisations de macOS », dans « Dossiers et autorisations » : quoi faire si macOS bloque Agion.
- Quitter Agion pendant qu'une session travaille demande confirmation : annuler, quitter, ou quitter
  quand tout est fini. Fermer ou redémarrer l'ordinateur n'est jamais retenu.
- Un fichier glissé et tenu sur une conversation de la barre latérale l'ouvre, pour l'y déposer.
- Accélérer un script Python lent : l'agent trouve la fonction qui prend le temps, en écrit une
  version native en Rust ou avec Numba, et ne la garde que si elle donne les mêmes résultats sur
  300 entrées aléatoires, en étant plus rapide. Le script d'origine ne change pas.
- Garder sur le disque ce que le model local a déjà lu d'une conversation, en option dans « Model
  local » : après un redémarrage ou un changement de conversation, il ne relit que la suite.
  10 Go au plus, à vider dans « Stockage ».

### Modifié

- Les commandes shell et Python démarrent plus vite quand beaucoup de retours en arrière sont
  gardés : la taille de chacun est notée une fois pour toutes, au lieu d'être recomptée à chaque
  commande, et ce qu'une commande a changé se reconnaît à la date et à la taille des fichiers avant
  d'aller lire leur contenu.
- Quand deux connexions ont un model du même nom, Agion précise laquelle : dans les models récents,
  sous le message, dans les listes de choix et les comparaisons.
- Les models récents sont les mêmes dans toutes les conversations, avec une coche sur celui en cours.
- L'agent reçoit la liste des fichiers du dossier avec ton premier message, quel que soit le modèle :
  il ouvre directement les bons, sans commencer par la demander. Pas en discussion libre, ni dans ton
  dossier personnel, ni quand tu valides chaque action. Claude Code et Codex gardent leur méthode.
- L'agent groupe ses vérifications indépendantes dans une seule commande et ne relit plus un fichier
  qu'il vient d'écrire.
- Une demande d'autorisation ou une question attend ta réponse sans limite de temps, au lieu de cinq
  minutes. Une tâche planifiée attend une heure.
- Les réponses prouvées sont actives de base et discrètes : une ligne apparaît sous la réponse quand
  la preuve manque, rien quand elle est là. Un réglage déjà enregistré ne change pas.
- Sur macOS, Claude Code et Codex gardent leurs commandes dans leur propre sandbox. En sortir demande
  ton accord ; avec « Sans validation », c'est refusé. Le réglage est dans « Dossiers et
  autorisations » ; s'il est déjà enregistré, il ne change pas.
- Réglages réorganisés : douze pages au lieu de dix-huit, avec des onglets. Les longues listes (actions
  toujours autorisées, tools, models des subagents) se replient et se fouillent, et plus aucun réglage
  n'est caché dessous. « Relecture » rejoint « Réponses et limites », les emplacements « Stockage », le
  compteur de tokens et le minuteur du cache « Apparence ».
- « Enregistrer et fermer » dans les réglages où l'on fait un choix avant de reprendre son travail :
  général, models, réponses, limites, instructions, autorisations. Les autres pages restent ouvertes et
  confirment l'enregistrement, comme Ctrl+S partout.
- Dans les réglages, le trait glisse d'un onglet à l'autre et le contenu arrive du même côté.
- Sur macOS, le workspace proposé à une nouvelle installation est `~/Agion`, hors de Documents. Celui
  déjà enregistré ne change pas.

### Corrigé

- Aucun tool de l'agent ne peut plus ouvrir la clé qui chiffre les API keys, ni la clé d'accès d'un
  serveur, même sans validation.
- Une tâche planifiée qui n'a pas de place pour démarrer ne retient plus les suivantes.
- Une commande lancée sans validation ne peut plus déplacer le dossier `.git` pour en mettre un autre à
  sa place, avec ses propres hooks (macOS et Linux).
- Sur macOS, Agion ne demande plus l'accès à Téléchargements, Bureau et Documents au lancement. Il n'y
  cherche un model que depuis les réglages du model local, quand tu le demandes.
- Sur macOS, Agion ne demande plus le mot de passe du Mac après chaque mise à jour : la clé qui protège
  les API keys passe du trousseau à un fichier privé. macOS le demande une dernière fois pour la déplacer.
- Dictée : si la transcription finale revient vide ou échoue, le texte déjà affiché pendant que tu
  parlais est gardé. Si rien n'a été entendu, Agion le dit et nomme le micro utilisé.
- Appuyer sur Échap pendant qu'on glisse un fichier au-dessus d'Agion n'arrête plus l'agent.
- Remonter dans la conversation pendant que l'agent écrit ne ramène plus en bas : le moindre
  défilement vers le haut arrête le suivi, et revenir à la fin le reprend.
- On voit toujours que l'agent travaille : l'indicateur reste sous le texte déjà écrit, et Claude Code
  annonce l'action qu'il prépare, par exemple un long fichier.
- Côte à côte, écrire ou cliquer dans une conversation ne fait plus bouger l'autre : le panneau de
  droite reste celui de la conversation où il a été ouvert, et « Une réponse est en cours dans… »
  attend que tu écrives.
- Après l'envoi d'un message, la conversation suit de nouveau la réponse jusqu'en bas.

## [0.4.1] - 2026-12-30

### Ajouté

- Page « Stockage » dans les réglages : ce qu'Agion garde sur l'ordinateur (models, dictée,
  conversations, copies de fichiers…), avec un bouton pour supprimer ou vider ce qui peut l'être.
  Chaque suppression dit d'abord ce qui sera perdu.
- Journal des erreurs : Agion note ses pannes et celles de sa fenêtre dans `logs/agion.log`, sans les
  API keys. Après un arrêt brutal, il y indique au lancement suivant le rapport de macOS. Il s'ouvre
  depuis la page « Stockage ».
- ⌘F cherche dans la conversation et passe d'un passage à l'autre. Un résultat de la recherche de la
  barre latérale s'ouvre directement au bon endroit.
- Échap arrête l'agent. ⌘Entrée accepte ce qu'il demande, et le temps restant est affiché.
- Un message en attente peut être repris pour le modifier, ou retiré.
- Flèche haut, dans une zone vide, reprend ton dernier message. Les brouillons sont gardés après un
  redémarrage.
- « Copier » sous tes propres messages, et l'heure de chaque message au survol.
- Groupe « Récents » dans le menu des models, zoom avec ⌘+, ⌘− et ⌘0, liste des raccourcis avec ⌘/.
- Pastille sur l'icône du Dock quand l'agent attend une réponse.

### Modifié

- La dictée se charge quand tu commences à dicter, et non plus à l'ouverture d'Agion. Elle rend
  la mémoire (environ 800 Mo) après 10 minutes sans dictée.
- Pendant le travail de l'agent, chaque action s'ajoute à la suite d'un petit fichier au lieu de
  réécrire toute la conversation. Mesuré sur une conversation de 7 Mo : 22 Mo écrits au lieu
  de 1 537.
- Les réponses prouvées sont désactivées de base, y compris sur une installation existante. Elles
  s'activent dans Réglages, « Relecture » ; désactivées, plus rien ne s'affiche sous les réponses.
- Le bouton « Tout copier » suit le défilement : il reste visible tant que le bloc l'est, sans en
  sortir. La fin d'une longue ligne n'est plus cachée dessous. Une fois cliqué, il passe au vert et
  affiche « Copié ».
- Supprimer une conversation ne demande plus de confirmation : « Annuler » reste affiché 8 secondes.
- Les messages d'erreur restent jusqu'à ce que tu les fermes. Les messages passent en haut de la
  fenêtre pour ne plus couvrir la zone de texte.
- Une conversation se rouvre là où tu l'avais laissée. Taille et position de la fenêtre, et barre
  latérale masquée, sont retenues.
- Écrire hors d'un champ écrit dans la zone de texte, et le curseur y revient après un menu.
- Les recherches ignorent les accents.
- « cache expiré » remplace « expiré », avec une explication au survol.

### Corrigé

- Un message resté sans réponse garde un bouton « Renvoyer », même une fois l'erreur masquée, la
  conversation quittée ou Agion redémarré. Si l'agent avait commencé à travailler, « Relancer »
  reprend où il en était. « Refaire la réponse » ne reste plus sous la réponse précédente.
- Sur Mac, Agion pouvait se fermer d'un coup quand sa fenêtre abandonnait le chargement d'un
  fichier. Une erreur interne n'arrête plus que la conversation touchée, qui propose « Relancer ».
- Une API key manquante ou refusée est dite clairement, avec la page où la mettre, à la place d'une
  erreur 401. Vaut pour tous les services.
- L'erreur d'une conversation ne disparaît plus quand tu en ouvres une autre.
- Une copie refusée par le système affiche « Copie impossible » au lieu de ne rien dire.
- Tableaux des réponses : une colonne étroite ne coupe plus un nombre en deux. Un tableau trop large
  défile dans son cadre. Espacements des titres, listes et citations revus.
- Choisir un model avec Entrée ne rouvre plus le menu.
- La fin d'une réponse n'est plus cachée quand la zone de texte grandit.

## [0.4.0] - 2026-12-29

### Ajouté

- Réponses prouvées : sous une réponse qui dit « testé », « vérifié » ou « le build passe », Agion
  affiche la commande qui le montre, ou signale qu'elle a échoué, qu'elle date d'avant la dernière
  modification ou qu'elle n'existe pas. Dans ces cas, l'agent est prié une fois de vérifier ou de
  corriger sa phrase (Réglages, « Relecture », pour le couper). Vaut pour tous les models et tous les
  agents. Une preuve dit ce qui a tourné, pas que la réponse est vraie.
- Interface en anglais, au choix dans les réglages, « Général ». Une nouvelle installation suit la langue
  de l'ordinateur ; une installation existante reste en français.
- Claude Code et Codex peuvent garder leurs commandes dans leur propre sandbox (macOS, désactivé
  de base, Réglages, « Dossiers et autorisations »).
- Bouton « Tout copier » sur les blocs de texte et de code.
- Les installateurs peuvent être signés pour macOS et Windows dès que les certificats sont donnés à
  GitHub (`docs/ARCHITECTURE.md`).
- Alertes et arrêts (Réglages) : un montant qui te prévient et un autre qui arrête l'agent, en
  argent, en tokens ou en minutes. Ils se règlent pour une conversation, une journée, un subagent,
  un objectif `/goal` et une tâche planifiée.
- Tâches planifiées lancées par un événement : un fichier déposé dans un dossier, une pull request
  ouverte ou la CI en échec. Ce qui était déjà là au moment du réglage ne lance rien.
- Comparer des models : la même demande part vers 2 à 4 models (`/compare` ou la palette), leurs
  réponses, durées et coûts s'affichent côte à côte. S'ils modifient des fichiers, chacun travaille
  dans sa copie git et tu gardes les changements d'un seul.
- Schémas Mermaid et formules mathématiques (`$…$`, `$$…$$`) dessinés dans les réponses, aux
  couleurs du thème.
- Recherche par le sens dans les conversations : « papiers pour partir à l'étranger » trouve celle
  sur ton passeport. Un petit model de 115 Mo se télécharge depuis les réglages, puis tout est
  calculé sur l'ordinateur.
- Dictée vocale sur Mac : le model Whisper large-v3 turbo (547 Mo) se télécharge dans les réglages,
  onglet « Voix », puis tourne sur la puce graphique. Ta voix ne quitte pas l'ordinateur. Avant,
  le bouton micro répondait « Ce système ne donne pas accès au microphone. ».
- Lire une réponse à voix haute, avec les voix installées sur l'ordinateur. La voix et la vitesse se
  choisissent dans les réglages.
- Plusieurs comptes Claude Code : Agion trouve leurs dossiers de configuration
  (`~/.claude`, `~/.claude-perso`…) ou prend celui que tu lui donnes. Chacun a son nom,
  affiché avec le model sous la zone de saisie.
- Les autres agents de l'ordinateur servent de models comme Claude Code, avec leur propre connexion :
  Codex (abonnement ChatGPT), Command Code, Gemini CLI, OpenCode et Cursor. Ils passent par les
  validations, les copies de fichiers, les hooks, les limites et les outils d'Agion (subagents, sites,
  conversations en parallèle). Codex peut avoir plusieurs comptes et montre son quota dans `/usage`.
- Reprendre aussi les sessions commencées dans Codex, OpenCode et Command Code.
- Reprendre dans Agion une session commencée dans Claude Code : depuis une nouvelle conversation ou
  la palette de commandes, pour tous les comptes de l'ordinateur. Agion continue sur une copie, la
  session d'origine ne change pas.
- Importer les skills des autres agents de l'ordinateur (Réglages, Skills) : tous les comptes Claude
  Code, plugins compris, Codex, Cursor, OpenCode et les autres. Agion les copie avec leurs fichiers
  et les active : ils sont aussitôt dans le menu `/`, qui défile avec les flèches.
- Conversations en parallèle sur un même projet : l'agent voit ce que font les autres
  (`other_sessions`) et leur écrit (`tell_session`), avec le model d'Agion comme avec Claude Code.
  Agion prévient celle qui change un fichier qu'une autre a changé.
- `Ctrl+Tab` ouvre la conversation suivante de la liste, `Ctrl+Maj+Tab` la précédente.
- `/usage` montre dans la conversation ses tokens, son coût et son context, puis le quota du compte
  (part utilisée, heure de remise à zéro) ou le crédit restant, selon ce que le service communique.
  `/stats` ouvre la même carte, qui remplace le message passager.
- Compacter sans résumé (Réglages, Agent) : Agion remplace le début de la conversation par un
  relevé (tes demandes, les fichiers lus et modifiés, les derniers appels, le plan), au lieu de le
  faire résumer par le model. Immédiat et sans token, surtout utile en local.
- Terminal intégré : un onglet montre la sortie de chaque site ou commande que l'agent laisse tourner,
  avec de quoi l'arrêter. Il s'ouvre seul quand l'agent lance un site, et l'agent n'ouvre plus
  l'application Terminal.

### Modifié

- Validations : Agion lit la commande et ne demande plus pour ce qui ne fait que lire, ni pour les
  tests et le build du projet quand le sandbox les retient. Chaque demande dit pourquoi elle est là.
  Lire un fichier de clés demande un accord, et une suppression le demande à chaque fois. « Toujours
  autoriser » retient le genre de la commande dans ce dossier, et non plus son texte exact.
- Clés et jetons chiffrés : par le trousseau de macOS, par la session sous Windows. Une version plus
  ancienne d'Agion ne sait pas les relire.
- Réglages : huit pages passent derrière « Réglages avancés ». Une page déjà utilisée reste visible, et la
  recherche les trouve toutes.
- Dictée : une nouvelle installation reconnaît seule la langue parlée.
- Cache des prompts : chaque service reçoit ce qu'il lui faut pour ne pas relire toute la
  conversation à chaque étape. Claude avec une clé Anthropic, par OpenRouter ou un autre service n'en
  profitait pas ; Qwen et MiniMax non plus là où il faut le demander. Les tokens écrits dans ce cache
  sont comptés.
- Longues conversations : les fichiers écrits il y a longtemps et les lectures périmées (fichier
  modifié ou relu depuis) ne sont plus renvoyés en entier au model, quel qu'il soit. Il peut les
  retrouver en les relisant.
- Panneau de droite (page, fichiers, activité, historique) : chaque conversation a le sien, il ne
  reste plus ouvert en passant à une autre.
- Télémétrie de Claude Code, si tu l'as activée : ce qu'Agion lui demande y porte le nom `agion`
  (`service.name`), au lieu de se confondre avec tes sessions du terminal.
- Liste des conversations : les dates (« Aujourd'hui », « Hier ») se distinguent nettement des
  noms de conversations.

### Corrigé

- `/skill` avec un compte Claude Code : le skill lui est envoyé en entier, au lieu de lui demander
  d'appeler un tool qu'il n'a pas.
- Claude Code restait dans un sous-dossier après un `cd` : ses commandes suivantes échouaient, et
  Agion les jugeait depuis le mauvais dossier. Chaque commande part maintenant du dossier de la
  conversation.
- « Aucun usage aujourd'hui » ne bougeait jamais avec un compte Claude Code : ses réponses comptent
  maintenant dans les tokens du jour.
- Fichiers changés par une commande ou par Python : ils apparaissent dans le panneau de
  fichiers comme modifiés par l'agent, et déclenchent les hooks de fin et la relecture, comme les autres.
- Models DeepSeek : leur réflexion leur est renvoyée d'office, quel que soit le service, y compris
  sur les connexions déjà créées. Sans elle, l'agent pouvait refaire son plan sans fin sur une
  longue tâche. Le réglage de la connexion permet toujours de la couper.
- Passage à un agent de l'ordinateur après un « Compact » : il reçoit aussi tes demandes du début, mot
  pour mot, et pas seulement le résumé.
- Un service qui refuse la réflexion renvoyée n'arrête plus la conversation : elle continue sans.
- Passage à Claude Code, ou d'un compte Claude à l'autre, au milieu d'un travail : il reçoit aussi ce
  qui a été fait depuis la dernière demande, au lieu de tout recommencer. Une action qui a échoué lui
  est signalée comme telle.
- « Sans validation » vaut aussi pour les commandes de Claude Code quand le sandbox est activé :
  elles ne demandent plus ton accord.
- Site lancé par Claude Code : il s'affiche dans la page en direct et continue de tourner après la
  réponse, jusqu'à la fermeture d'Agion. Avant, le panneau annonçait toujours « Ce site ne tourne plus ».
- Menu des models : plus grand, et ouvert vers le bas quand la place manque au-dessus.
- Menu des efforts : la description de « Max » passe à la ligne, sans barre de défilement.

## [0.3.0] - 2026-12-24

### Ajouté

- Objectif : `/goal <objectif>` garde l'agent au travail jusqu'à ce qu'il soit atteint,
  ou jusqu'à ce qu'il dise ce qui le bloque.
- `@` dans la zone de saisie cherche un fichier du dossier et le joint au message.
- Subagents en arrière-plan : l'agent continue pendant qu'ils travaillent et reçoit leur
  résultat tout seul. Il est aussi prévenu quand une commande en arrière-plan se termine.
- Subagents personnalisés (réglages, « Subagents ») : nom, rôle, consignes, model, effort
  et droit de modifier.
- Sur Mac, `npm run app:build` prépare aussi `llama-server` : une seule commande suffit.
- Copie git : une conversation peut travailler dans sa propre copie du dépôt, sur sa
  branche, sans gêner les autres.
- Pull requests : panneau pour les lire, noter une ligne, envoyer les notes à l'agent ou
  les publier, et en ouvrir une. Demande GitHub CLI (`gh`).
- Dupliquer une conversation, en entier ou depuis un message.
- Téléphone (réglages, « Général »), désactivé de base : un QR code ouvre une page pour
  suivre l'agent, lui répondre et valider ses actions depuis le même réseau.
- Souris et clavier (réglages, « Tools »), désactivé de base et sous Windows seulement :
  l'agent voit l'écran, clique et tape dans les programmes.
- Hook « Avant une action » : une commande qui échoue bloque l'action, et l'agent lit
  pourquoi. Vaut aussi pour Claude Code.
- Instructions de projet : `CLAUDE.md` est lu aussi, et celles d'un sous-dossier arrivent
  quand l'agent y travaille.
- Sous Windows, les commandes passent par le vrai bash de Git quand il est installé.
- Dictée vocale : le bouton micro de la zone de saisie enregistre ta voix et l'écrit.
  Whisper large-v3 reste chargé en mémoire, les mots apparaissent pendant que tu parles,
  Entrée arrête et insère le texte, Échap annule. Réglages, « Dictée vocale » : la langue
  et l'état du moteur.
- Écran d'accueil : une scène de saison en 3D sur toute la conversation vide. Flocons,
  pétales, lucioles ou feuilles selon le mois, avec profondeur, parallaxe à la souris,
  particules repoussées par le curseur et rafale au clic.
- Bas de la barre latérale : ce que la journée a consommé (coût et tokens, ou tokens
  seuls sans prix) à la place du nom du model. Le model local est compté aussi.
- Minuteur du cache, plugin intégré et activé : en haut de la conversation, le temps
  qu'il reste avant que le provider oublie le cache, et combien de tokens il garde.
- Remarques sur une ligne : dans le panneau de fichiers, un clic sur un numéro de ligne
  ouvre une note. Elles partent toutes ensemble à l'agent.
- « Revenir ici » sous un message : la conversation repart de là et les fichiers que
  l'agent a modifiés depuis retrouvent leur état d'avant.
- Model de secours, désactivé de base : à une limite d'usage, un autre model reprend la
  conversation au lieu d'attendre.
- Relecture par un autre model, désactivée de base : il lit les changements avant que
  l'agent rende son travail, une fois par demande.
- Réglages réorganisés en cinq groupes, chaque page avec une phrase d'explication :
  Application (Général, Apparence, Dictée vocale), Model (Models, Providers, Réponses et
  limites, Subagents, Relecture), Personnalisation (Instructions, Mémoire, Skills), Ce que
  l'agent peut faire (Dossiers et autorisations, Tools, Web) et Extensions et automatismes
  (Plugins, Serveurs MCP, Hooks, Tâches planifiées).
- Panneau de fichiers : l'arborescence reste toujours affichée à côté du fichier ouvert,
  avec coloration syntaxique. Les modifications de l'agent s'y voient en direct, en vert
  et en rouge ; « Suivre l'agent » ouvre chaque fichier qu'il modifie.
- Terminal sous la conversation, dans son dossier : bouton en haut ou Ctrl + J.
- Zone de saisie : model, effort, dossier, branche git, fichiers à commiter, context et
  titre sont écrits dans sa bordure.
- Compteur de tokens : le détail par subagent (entrée, cache, sortie, total) et une
  estimation par tool, du plus au moins coûteux.
- Hooks (réglages, « Hooks ») : tes commandes lancées après chaque modification de
  l'agent ou à la fin de son travail, comme un formatage ou des tests. Une erreur lui
  revient pour qu'il corrige. Vaut aussi pour Claude Code.
- Vieux résultats de tools raccourcis avant de résumer la conversation. Le texte entier
  reste dans un fichier que l'agent peut relire. Après une pause assez longue pour que
  le cache du provider ait expiré, c'est fait dès 10 000 tokens à gagner au lieu de
  40 000 : tout est relu de toute façon. Claude Code gère les siens : il reçoit
  seulement la limite de longueur des sorties de commandes.
- Une nouvelle conversation n'entre dans la liste qu'à son premier message. Laissée
  sans message, elle revient au clic suivant avec le texte déjà tapé.
- Clic droit sur une conversation : son menu s'ouvre. Sur une sélection, il épingle ou
  supprime toutes celles qui en font partie.
- Termes de l'IA en anglais dans toute l'interface : model, provider, skill, tool,
  subagent, context, thinking, sandbox, et les efforts None, Minimal, Low, Medium,
  High, XHigh, Max. Le reste est en français ; la recherche des réglages accepte les deux.
- Moins d'usage consommé : une conversation est résumée à partir de 200 000 tokens,
  même si son modèle en accepte plus, car chaque étape la relit en entier. Réglable
  dans « Agent », « Auto-compact ». Vaut aussi pour Claude Code.
- Conversation Claude lourde et en pause depuis plus d'une heure : Agion propose de
  la résumer avant le prochain message, qui la ferait relire en entier au prix fort.
- Images, sons et vidéos dans l'app : PNG, JPEG, WebP, SVG, GIF, AVIF, MP3, WAV, OGG,
  FLAC, M4A, MP4, WebM. Ceux que l'agent montre s'affichent ou se jouent dans sa
  réponse ; un clic sur un fichier de ce type l'ouvre dans le panneau, plus dans une
  autre application. 60 Mo au plus par fichier.
- Plusieurs conversations à la fois : Ctrl + clic en ajoute ou en retire une, Maj +
  clic prend toutes celles entre les deux. On peut alors les épingler, les ranger
  dans un projet ou les supprimer ensemble.
- « Discuter librement », à côté de « Travailler dans un dossier » : une conversation sans dossier de travail. L'agent parle,
  répond et cherche sur le web ; il garde ses outils et part du dossier personnel si
  tu lui demandes un fichier. Avec le bac à sable ou le mode restreint, il reste dans
  l'espace de travail des réglages.
- Limite d'utilisation atteinte : Agion affiche l'heure de reprise, attend et reprend
  tout seul, tant que l'app reste ouverte. « Arrêter » annule l'attente. Vaut pour
  Claude Code et pour les services en ligne qui disent quand revenir (6 h au plus).
- Sous-agents en direct : une piste par agent dans la conversation, sur la même
  échelle de temps, avec un bloc de couleur par action. Un clic ouvre une piste :
  ses actions, ce qu'il écrit, puis sa conclusion. Tout reste lisible une fois le
  travail fini. Ceux de Claude Code s'affichent aussi.
- Sous-agents en parallèle : sur un modèle en ligne, ils travaillent en même temps,
  vingt au plus, y compris ceux qui modifient des fichiers. Leurs demandes d'accord
  s'affichent l'une après l'autre. Sur un modèle local, ils passent l'un après l'autre.
- Journal des appels : chaque requête à un modèle, local ou en ligne, laisse une
  ligne dans `calls/` (dossier, modèle, effort, tokens, durée), sans message ni
  clé. Un outil de suivi comme Captation peut la lire.
- « Compacter », à côté du choix du modèle : le modèle choisi, de n'importe
  quelle connexion, Claude Code compris, résume la conversation puis la continue sans la relire en
  entier. En cas d'échec, le modèle actif ne change pas.
- Liste des modèles : ceux de chaque connexion et les fichiers de cet ordinateur,
  en entier, avec une recherche. Elle est gardée d'un lancement à l'autre. Choisir
  un autre modèle local le charge aussitôt.
- Fournisseurs, dans leur propre page des réglages, à part des modèles : OpenRouter,
  CommandCode, Fireworks, Hugging Face, Cloudflare ou un autre. Tous leurs modèles
  arrivent seuls dans le sélecteur, et un interrupteur dit lesquels les sous-agents
  peuvent utiliser. Une connexion déjà faite à l'un d'eux y passe d'elle-même.
- Claude Code dans Agion : s'il est installé sur l'ordinateur, la page Fournisseurs
  propose de l'utiliser, avec le compte où il est déjà connecté. Agion ne voit ni le
  mot de passe ni les jetons. Tes validations, la copie des fichiers avant chaque
  modification, l'aperçu et « Annuler ces modifications » valent aussi pour lui. Il
  garde ses propres outils et ne travaille pas dans le bac à sable d'Agion : si tu
  l'as activé, chacune de ses commandes te demande ton accord.
- Modèles servis au format Messages d'Anthropic, comme les Claude de CommandCode :
  outils, images, réflexion et cache compris.
- Modèles des sous-agents (Réglages, Outils) : active ou exclus chaque modèle. Un
  modèle exclu n'est jamais appelé, même s'il tient la conversation. « Tout
  autoriser » et « Tout retirer » valent pour une connexion entière ou pour le
  résultat d'une recherche.
- Réglages plus aérés, et une page par connexion dans Modèles au lieu d'un seul
  long formulaire. Les limites et les en-têtes habituels d'une connexion sont dans
  les réglages avancés.
- Pendant l'attente du modèle, un mot qui change toutes les quelques secondes. La
  réflexion en cours défile avec ce qui s'écrit, sauf si tu remontes la lire.
- Compteur de tokens, plugin intégré : en haut de chaque conversation, les tokens
  envoyés, écrits et lus en cache, mis à jour pendant le travail de l'agent. Un clic
  donne le détail par modèle et le coût. Il se désactive dans Réglages, Plugins.
- Conversations côte à côte, à deux ou plus : glisse-les depuis la barre latérale à
  l'endroit voulu de la fenêtre, ou choisis « Ouvrir à côté » dans leur menu. Quand la
  place manque, elles défilent de gauche à droite. Glisse la ligne qui les sépare pour
  changer leur largeur ; un double-clic les égalise. La barre latérale les entoure d'un
  même cadre, et elles se rouvrent ensemble. « Séparer », dans le menu ou en haut de
  chacune, en retire une du groupe.
- Résultat de chaque demande, sous sa réponse : les images de ce qui a été fait, les
  fichiers créés, modifiés ou supprimés, à ouvrir d'un clic. « Annuler ces
  modifications » remet les fichiers comme avant, sous-agents compris. Ce qu'une
  commande a changé reste, et l'écran le dit.
- Aperçu en direct : la page que l'agent écrit, ou le site qu'il lance, s'affiche à
  côté de la conversation et suit chaque modification.
- Accueil d'une conversation vide : ce qui est en cours ou attend ta validation, puis
  tes dernières conversations en vignettes.
- Apparence : huit ambiances (Sable, Ardoise, Mousse, Encre, Lagon, Lavande, Pivoine,
  Miel), en clair et en sombre, chacune avec sa couleur principale, et des textes qui
  restent lisibles sur tous les fonds. Tu peux aussi choisir ta propre couleur
  principale, ajustée si elle manque de contraste.
- Son discret à la fin d'une réponse et quand l'agent attend ta validation, coupé par
  défaut.
- Un double-clic sur une conversation de la barre latérale la renomme, et son menu
  lui donne une couleur, prise dans la liste ou au choix.
- Images envoyées à tous les modèles en ligne, sans option à cocher. Si un service
  les refuse, la demande repart sans elles.
- Barre de la zone de saisie sur une ligne : elle se resserre avec la fenêtre et les
  panneaux.
- Nouvelle typographie, Geist et Geist Mono, livrée avec l'application : le rendu
  est le même sous Windows et macOS.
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

- Écran d'accueil : la scène de saison n'a plus de fond en dégradé (halo et rayons
  d'été retirés) ; seules les particules animent le fond de l'app.
- Dictée vocale : les ondes défilent deux fois plus lentement (environ trois secondes
  pour traverser la barre) et prennent la couleur principale de l'interface, sans le
  point rouge ni le halo trop vif.
- Plan : la liste défile toute seule pour garder l'étape en cours sous les yeux.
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

- Écran d'accueil : le menu des models ne dépasse plus en haut de la fenêtre, le champ de
  recherche reste visible.
- La ligne de statut (model, dossier, branche git, context) est rentrée dans la zone de
  saisie, sur le fond de l'app : elle ne déborde plus au-dessus de la bordure arrondie
  et ne forme plus de bloc sombre sur l'écran vide.
- Le plan avance. L'agent l'écrivait une fois puis ne le touchait plus : le panneau
  restait sur « 0 sur 6, interrompu ». Après quatre étapes sans mise à jour, un rappel
  lui redonne le plan affiché et demande de le tenir à jour ; le plan en cours figure
  aussi dans la note « Contexte actuel » du message suivant.
- Le panneau du plan ne recouvre plus la ligne de statut de la zone de saisie (model,
  dossier, branche git, context).
- « Choisir un autre dossier » ouvre enfin le sélecteur de dossier. Le plugin de
  dialogue de Tauri ne montrait aucune fenêtre ici : les sélecteurs de dossier et de
  fichiers passent par des commandes Agion dédiées, sur leur propre thread, et une
  erreur s'affiche au lieu d'un clic sans réponse.
- L'app ne se fige plus quand on redimensionne des conversations côte à côte : le
  calcul des largeurs tournait sans fin si le curseur revenait à son point de départ
  ou ne bougeait que de haut en bas.
- L'agent ne reste plus muet. Avec Claude Code, une tâche de fond coupée à la fin
  d'un message faisait passer sa notification pour la réponse au message suivant :
  Agion attend maintenant que ton message soit lu et répondu. Une réponse vide est
  redemandée une fois à un modèle, puis signalée ; Claude Code la signale aussitôt.
- Un message écrit pendant que Claude Code travaille est lu à l'étape suivante, et
  non plus à la fin. Plusieurs messages en attente reçoivent tous une réponse.
- Claude Code ne lance plus de sous-agents sur ses propres modèles. Il passe par
  ceux d'Agion, avec les seuls modèles que tu as activés, et jamais par défaut avec
  celui de la conversation. Sans modèle activé, il travaille seul.
- L'agent n'est plus enfermé dans l'espace de travail : c'est seulement là qu'il
  commence. Il lit, regarde des images, modifie et ouvre des pages partout sur
  l'ordinateur, selon le mode de validation choisi. Pour l'y garder, active « Mode
  restreint » (Réglages, Autorisations), qui remplace « Autoriser tout l'ordinateur ».
- Une commande arrêtée, par le délai ou par « Arrêter », s'arrête avec tout ce qu'elle
  a lancé. Sous Windows, la suite d'un `a & b` ou un programme lancé par Git Bash
  continuait en arrière-plan.
- Sous Windows, une commande qui commence par un chemin entre guillemets et en
  contient d'autres se lance.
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
  reçoit pas d'images si son modèle est connu pour ne pas les lire.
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

[Unreleased]: https://github.com/emmanuellion/agion/compare/v0.11.0...HEAD
[0.11.0]: https://github.com/emmanuellion/agion/compare/v0.10.1...v0.11.0
[0.10.1]: https://github.com/emmanuellion/agion/compare/v0.10.0...v0.10.1
[0.10.0]: https://github.com/emmanuellion/agion/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/emmanuellion/agion/compare/v0.8.1...v0.9.0
[0.8.1]: https://github.com/emmanuellion/agion/compare/v0.8.0...v0.8.1
[0.8.0]: https://github.com/emmanuellion/agion/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/emmanuellion/agion/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/emmanuellion/agion/releases/tag/v0.6.0
[0.5.6]: https://github.com/emmanuellion/agion/releases/tag/v0.5.6
[0.5.5]: https://github.com/emmanuellion/agion/releases/tag/v0.5.5
[0.5.4]: https://github.com/emmanuellion/agion/releases/tag/v0.5.4
[0.5.3]: https://github.com/emmanuellion/agion/releases/tag/v0.5.3
[0.5.2]: https://github.com/emmanuellion/agion/releases/tag/v0.5.2
[0.5.1]: https://github.com/emmanuellion/agion/releases/tag/v0.5.1
[0.5.0]: https://github.com/emmanuellion/agion/releases/tag/v0.5.0
[0.4.1]: https://github.com/emmanuellion/agion/releases/tag/v0.4.1
[0.4.0]: https://github.com/emmanuellion/agion/releases/tag/v0.4.0
[0.3.0]: https://github.com/emmanuellion/agion/releases/tag/v0.3.0
[0.2.0]: https://github.com/emmanuellion/agion/releases/tag/v0.2.0
[0.1.0]: https://github.com/emmanuellion/agion/releases/tag/v0.1.0
