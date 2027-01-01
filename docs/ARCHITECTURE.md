# Architecture d'Agion

## Vue d'ensemble

Agion est une application Tauri 2 :

- **frontend** React 18 + TypeScript + Vite, rendu dans la WebView système ;
- **backend** Rust, seul à parler au système de fichiers, au réseau et au processus `llama-server` ;
- **sidecar** `llama-server` compilé depuis le fork `llama.cpp-olala`, empaqueté avec l'application.

Le backend expose des commandes `invoke` et pousse des événements (`agion://agent`, `agion://server`, `agion://task`) vers la WebView.

Deux boucles de fond tournent tant que l'application est ouverte :
`server::idle_watch` décharge le modèle local resté sans message, et
`schedule::watch` lance les tâches planifiées arrivées à échéance (toutes les
30 secondes ; leur dernier lancement et la façon dont il s'est
terminé sont notés dans `schedule.json`). Elle regarde aussi les déclencheurs
(`schedule/triggers.rs`).

## Cycle de vie

### Démarrage

```
main() → AppState::new(app)
          ├─ charge config.json (ou défauts)
          ├─ crée l'espace de travail
          ├─ charge les sessions JSON
          ├─ construit le client HTTP
          └─ ServerManager
        → si auto_start et modèle configuré : start_server()
             ├─ choisit un port libre
             ├─ lance llama-server (logs dans logs/)
             └─ monitore /health en tâche de fond
```

L'interface charge ensuite config, sessions, modèles détectés et statut serveur, puis affiche l'onboarding si aucun modèle n'est configuré.

### Import automatique du modèle

Au démarrage, si `model_path` est vide ou pointe vers un fichier disparu,
`AppState::new` appelle `config::auto_import_model` :

1. scan peu profond de `~/Models`, `~/models`, du dossier personnel et du dossier
   `models/` d'Agion ; hors macOS, aussi de `Téléchargements`, `Bureau` et
   `Documents`. macOS demande une autorisation pour ces trois dossiers : ils n'y
   sont lus qu'à la demande, depuis les réglages du model local ;
2. sélection selon la plateforme (bf16/Metal sur macOS, q5/q6 sur Windows) ;
3. lien physique vers `app_data/models/` (copie si le volume diffère) ;
4. application de réglages sûrs (`-ngl 0` pour un modèle quantifié, cache KV
   q8_0, mode faible RAM si la RAM est limitée) ;
5. sauvegarde de la config, puis démarrage normal du serveur.

C'est ce qui rend le zip de distribution autonome : le `.gguf` est posé à côté
de l'installateur, l'app le trouve au premier lancement (sur macOS, l'utilisateur le choisit), puis le dossier extrait
peut être supprimé (le lien physique conserve les données).

### Un message

```
send_message(session_id, content)      regenerate(session_id)
  └─ start_run
       ├─ refuse si une génération est déjà en cours
       ├─ ajoute le message utilisateur (ou tronque après le dernier)
       ├─ émet run_started avec l'historique
       └─ spawn run_agent(...)

Run::drive
  pour chaque étape (la dernière est réservée à la réponse)
    ├─ context::prepare : compte, résume ou écarte les anciens tours
    ├─ ChatClient::stream_chat (jusqu'à 2 nouveaux essais sur erreur transitoire)
    ├─ émet les deltas (contenu, raisonnement, nom de l'outil en préparation)
    ├─ les lectures qui se suivent, sans approbation, s'exécutent ensemble ;
    │  les `delegate` en lecture seule aussi, sauf sur un modèle local
    └─ pour chaque appel d'outil :
         ├─ validation JSON Schema des arguments
         ├─ ToolRegistry::assess : chemins résolus, risque, résumé
         ├─ refus si lecture seule (mode plan, sous-agent sans `write`)
         ├─ approbation éventuelle
         ├─ exécution (ou sous-agent pour `delegate`, question pour `ask_user`)
         ├─ après une modification, erreurs du fichier jointes au résultat
         └─ message `tool` persisté, événement tool_finished
```

### Annulation

`cancel_run` positionne le drapeau partagé. `stream_chat` vérifie le drapeau toutes les 250 ms ; l'abandon du flux coupe la génération côté serveur. Une approbation en attente est refusée.

## Modules Rust

| Module | Rôle |
|---|---|
| `lib.rs` | builder Tauri, plugins, auto-start, arrêt à la fermeture |
| `state.rs` | `AppState`, chemins, chargement config/sessions |
| `panics.rs` | une panne dans une tâche arrête cette tâche, pas l'application : `caught` et `watched` autour des exécutions, `held` pour reprendre un verrou laissé par une panne |
| `journal.rs` | journal des erreurs, `logs/agion.log` (l'ancien dans `agion.1.log`) : macro `note!`, pannes, arrêt brutal vu au lancement suivant ; secrets retirés par `redact.rs`. La fenêtre y écrit par `log_error` (`src/lib/journal.ts`) |
| `storage.rs` | place occupée par partie et par modèle, ce qui se vide ; les commandes sont dans `commands/storage.rs` |
| `config.rs` | schéma des préférences, normalisation, découverte GGUF |
| `terminal.rs` | terminal de l'utilisateur, un pseudo-terminal par conversation, fermé avec elle ou avec l'app |
| `commands.rs`, `commands/` | commandes IPC, un module par domaine : `runs` (exécutions, `TauriHost`, tâches planifiées), `sessions`, `models`, `mcp`, `files`, `terminal`, `settings`, `dialog`, `pulls`, `voice`, `worktree`, `compare`, `meaning`, `storage` |
| `commands/runs/` | `host` (pont entre la boucle et la fenêtre), `start` (préparation et lancement d'une exécution) |
| `config/` | `models` (découverte et caractéristiques des modèles), `normalize` (valeurs corrigées à la lecture) |
| `agent/mod.rs` | boucle agent, garde-fous, sous-agents, hôte abstrait |
| `agent/answer.rs`, `calls.rs`, `plan.rs`, `questions.rs` | fin de réponse, exécution des appels d'outils, plan, questions à l'utilisateur |
| `agent/delegate.rs`, `reviewer.rs` | subagents attendus ; relecteur optionnel avant la fin |
| `agent/models.rs` | modèles proposés aux sous-agents : ceux de chaque connexion (`/models` ; au-delà de 30, celui de la connexion seulement ) et le modèle local, moins ceux que l'utilisateur exclut (`agent.subagent_models`) |
| `agent/background.rs` | sous-agents en arrière-plan : ils vivent dans l'exécution qui les a lancés et s'arrêtent avec elle |
| `agent/goal.rs` | objectif de la conversation (`/goal`), relancé jusqu'à ce que l'agent le dise atteint ou bloqué |
| `agent/limits.rs` | alertes et arrêts des réglages, regardés avant chaque requête au modèle : conversation, journée, sous-agent, objectif, tâche planifiée |
| `schedule/triggers.rs` | tâches lancées par un événement : fichier déposé (stable sur deux regards), pull request ouverte, CI en échec (par `gh`). Le premier regard note ce qui existe (`triggers.json`) sans rien lancer ; dix lancements par heure au plus |
| `commands/compare.rs` | même demande à 2, 3 ou 4 modèles, une conversation chacun, et une copie git chacun s'ils modifient ; les changements gardés arrivent dans le projet sans commit |
| `meaning.rs` | recherche par le sens : téléchargement du modèle (URL et SHA-256 fixés), index, recherche |
| `usage.rs`, `usage/` | consommation par connexion, jour et model (`usage.json`) ; `report.rs` garde en plus 90 jours par conversation, d'où le projet, et ce que la flamme a coûté et évité |
| `warm.rs`, `agent/claude_code/ping.rs` | cache gardé pendant les pauses, pour les conversations choisies (`Session::keep_warm`) |
| `discord.rs` | activité affichée sur le profil Discord, par le canal local de l'application Discord ; coupée par défaut |
| `voice.rs` | dictée : moteur chargé à la première dictée et libéré après 10 minutes sans, un processus qui échange du JSON par lignes. Windows : `worker/whisper_worker.py` ; macOS : `worker/whisper_worker.cpp`, lié à whisper.cpp |
| `starter.rs` | model local proposé au premier lancement : Qwen3.5 4B ou 9B selon la mémoire, réglages de départ |
| `download.rs` | téléchargement d'un modèle dont l'URL, la taille et le SHA-256 sont fixés, pour `meaning.rs`, `voice.rs` et `starter.rs` |
| `agent/on_demand.rs` | outils courants envoyés en entier, les autres en une ligne avec `use_tool` ; la liste ne change pas pendant une exécution, pour garder le cache du modèle |
| `skills.rs`, `skills/import.rs` | skills de l'utilisateur ; recherche de ceux des autres agents (`~/.<agent>/skills`, `~/.config/<agent>/skills`, comptes et plugins de Claude Code) et copie avec leurs fichiers |
| `plugins.rs` | plugins : lecture des formats, installation, ajout de leurs skills et serveurs MCP à la configuration d'une exécution |
| `agent/coverage.rs` | après plus de 6 étapes, un appel à part ne voit que la demande et la réponse, et dit ce qui manque ; l'agent est renvoyé une fois, avec le doute de `proofs` s'il y en a un. Même réglage (`agent.check_claims`), pas avec un model local. Un échec de l'appel ne retient jamais la réponse |
| `agent/proofs.rs`, `proofs/` | réponses prouvées : `claims` trouve ce que la réponse dit avoir vérifié, `runs` ce que le journal en montre (commande, résultat, fichiers changés depuis). Aucune requête au modèle pour comparer ; si la preuve manque, l'affirmation lui est renvoyée une fois. Actif de base (`agent.check_claims`) ; la fenêtre n'affiche que les doutes |
| `agent/prompt.rs` | prompt système, assemblé selon les outils offerts |
| `context.rs` | comptage de tokens, allègement des vieux messages (`context/cuts.rs`), compaction, écartement des vieux tours |
| `agent/claude_code.rs` | conversations tenues par le programme Claude Code de l'utilisateur, lancé tel quel : échange en JSON par lignes, validations et copies de fichiers d'Agion, messages lus en cours de travail, `delegate` d'Agion à la place de ses propres agents, `launch_site` et `command_status` pour que ses sites tournent dans `tools/shell/jobs.rs`, `other_sessions` et `tell_session`, reprise |
| `agent/claude_code/import.rs` | sessions commencées dans Claude Code : liste par compte, lecture de la dernière branche (un fichier qui ne se tient pas est refusé), reprise par `--resume --fork-session` pour laisser l'original intact |
| `agent/claude_code/` | `program` (trouver et lancer le programme ; chaque commande part du dossier de la conversation, là où Agion la juge), `talk` (échange avec lui). Consignes et outils ajoutés : moins de 5 000 caractères, un test y veille |
| `agent/claude_code/others.rs` | les autres agents (`config::Program`) : où est chacun, comment il démarre, ses comptes, models et sessions, questions à part |
| `agent/claude_code/bridge.rs`, `bridge/` | traduit leur protocole dans les lignes de Claude Code, que `talk` lit sans savoir qui parle : `codex` (`codex app-server`), `acp` (Agent Client Protocol : Command Code, Gemini CLI, OpenCode, Cursor), `lent` (outils d'Agion servis en MCP sur 127.0.0.1, derrière un chemin secret, le temps d'une réponse) |
| `llm/stream.rs` | lecture du flux de réponse |
| `llm/looping.rs` | repère une réponse qui tourne en rond |
| `mcp/transport.rs` | échange avec un serveur MCP, stdio ou HTTP |
| `sessions/request.rs` | messages envoyés au modèle |
| `tools/web/`, `tools/shell/jobs.rs` | moteurs de recherche, réseau et HTML ; commandes en arrière-plan |
| `llm.rs` | client HTTP SSE, repli sur les paramètres refusés par une API |
| `llm/messages.rs` | même client au format Messages d'Anthropic, pour les modèles servis seulement ainsi (`ApiProfile.messages_api`) |
| `sessions.rs` | messages, budget de contexte |
| `sessions/disk.rs` | persistance atomique : `<id>.json`, et pendant une exécution `<id>.steps.jsonl`, où chaque étape ajoute ses seuls changements. Le fichier entier est réécrit à la fin ; après un arrêt brutal, les étapes sont rejouées à la lecture |
| `tools/lean.rs` | ce que le modèle lit d'un résultat d'outil ; la conversation garde le JSON complet pour l'interface |
| `tools/hooks.rs` | hooks de l'utilisateur, après une modification (`edit`) ou avant la fin (`end`, trois relances au plus), ou avant une action qu'une erreur bloque (`before`) ; Claude Code les appelle par `hook_callback`. Les fichiers changés par une commande ou par Python comptent pour ceux de la fin, sauf ceux d'une commande laissée en arrière-plan |
| `tools/computer.rs` | souris et clavier, par l'API de Windows |
| `peers.rs` | conversations qui travaillent sur le même projet : `other_sessions`, `tell_session` (par la file des messages lus en cours de travail) et avis de fichier changé par deux d'entre elles |
| `desktop.rs` | ce qui demande une fenêtre : plugins, icône de la barre des menus, retour de la fenêtre (feature `desktop`) |
| `remote.rs`, `bin/agion-server.rs` | Agion sans fenêtre pour un serveur (feature `server`) : mêmes commandes, servies en HTTP sur 127.0.0.1 derrière une clé d'accès, événements dans un flux. `src/lib/remote.ts` prend dans le navigateur la place du pont de Tauri. Voir [SERVEUR.md](SERVEUR.md) |
| `sandbox.rs` | sandbox des commandes : Seatbelt sous macOS, AppContainer sous Windows, bubblewrap sous Linux |
| `phone.rs`, `phone.html` | page pour le téléphone, servie sur le réseau local |
| `mentions.rs` | fichiers cités par `@` dans un message |
| `tools/mod.rs` | types `ToolSpec`, `ToolRegistry`, plafonnement des sorties |
| `tools/catalog.rs` | la table des outils : une entrée par outil |
| `tools/consent.rs`, `consent/` | ce qui part seul et ce qui demande un accord, avec la raison affichée : `words` découpe une commande, `programs` dit ce que fait chaque programme. Une commande mal comprise demande |
| `tools/private.rs` | fichiers de clés et forme d'une clé : les lire demande un accord, et une nouvelle adresse web aussi ensuite |
| `tools/*.rs` | implémentations |
| `security.rs` | `PathGuard` et confinement |
| `vault.rs` | clés chiffrées dans les fichiers : AES-256-GCM sous macOS et Linux avec la clé dans `vault.key`, DPAPI sous Windows, en clair en développement |
| `server.rs` | `ServerManager`, arguments, health-check, logs |
| `events.rs` | types d'événements et statut serveur |
| `audit.rs` | écriture JSONL |
| `update.rs` | recherche, téléchargement et installation d'une nouvelle version |
| `main.rs` | point d'entrée |

## Contrat IPC

### Commandes principales

| Commande | Arguments | Retour |
|---|---|---|
| `get_config` / `save_config` | — / `config` | `Config` |
| `get_app_info` | — | version, chemins, binaire, statut |
| `list_models` | `everywhere` | candidats |
| `server_start` / `server_stop` / `server_restart` | — | `ServerStatus` |
| `server_status` / `server_logs` | — / `limit` | statut / texte |
| `list_sessions` / `create_session` / `get_session` | — / — / `id` | sessions |
| `delete_session` / `rename_session` | `id` / `id,title` | — / session |
| `send_message` | `sessionId`, `content` | — |
| `regenerate` | `sessionId` | — |
| `compact_session` | `sessionId`, `model` | messages résumés, tokens avant et après |
| `list_tools` | — | catalogue des outils |
| `cancel_run` | `sessionId` | — |
| `resolve_approval` | `callId`, `allow` | — |
| `get_audit_tail` | `limit` | texte |
| `get_usage_report` | — | 90 jours de tokens par jour, connexion, model et projet, les prix, la flamme |
| `get_storage` / `empty_storage` / `delete_model` | — / `part` / `path` | place occupée, mesurée après l'action |
| `log_error` | `text` | — |

Les arguments Rust `snake_case` sont exposés en `camelCase` côté JavaScript par Tauri.

### Événements

`AgentEvent` est une union étiquetée `type` :

`run_started`, `step`, `delta`, `restarted`, `message`, `activity`, `tool_started`, `approval_request`, `approval_resolved`, `tool_finished`, `context`, `context_compacted`, `context_trimmed`, `sub_agent`, `sub_agent_ended`, `goal`, `run_finished`, `error`.

`sub_agent` enveloppe un événement du sous-agent (`event`) avec l'appel qui l'a lancé (`call_id`). Ses actions sont gardées dans `meta.agent` du résultat, pour l'interface seulement.

`ServerStatus` : `stopped | starting | running | error`, port, modèle, PID, contexte, binaire, journal.

## Boucle agent et garde-fous

Un modèle, surtout un petit comme Olala 7A1B, peut :

- produire un contenu final **et** un `tool_call` dans le même message ;
- répéter des appels identiques ;
- enchaîner des outils différents alors qu'il a déjà la réponse.

Garde-fous :

1. **Cache des lectures** : un appel en lecture identique à un précédent reçoit le même résultat, avec une note. Toute écriture vide ce cache, pour qu'une relecture après modification voie le nouveau contenu.
2. **Écritures répétées** : un appel modifiant identique est refusé à la troisième fois. Une commande l'est aussi, seule ou en alternance avec d'autres, si rien de nouveau n'est sorti entre-temps : une commande inédite, une sortie qui change ou une modification remettent les comptes à zéro.
3. **Fin des outils** : après quatre étapes de suite faites seulement d'appels répétés, quatre étapes finies sur la même erreur ou quatre fois la même modification de fichier, le modèle doit répondre. Les outils restent dans la requête et une consigne est ajoutée à la fin : les retirer ferait relire tout le prompt au serveur, et certains modèles écrivent alors leur appel en texte. Un appel fait quand même est refusé.
4. **Réponse répétée** : un contenu identique au précédent est traité comme final.
5. **Dernière étape** : même consigne, pour conclure.
6. **Historique cohérent** : un appel ignoré n'est jamais stocké sans son résultat.
7. **Réponse coupée** : si la limite de tokens tronque les arguments d'un appel, le modèle est invité à écrire en plusieurs fois. Même message quand les arguments arrivent vides.
8. **Réponse en boucle** : `llm/looping.rs` lit la réponse pendant qu'elle arrive et coupe le flux quand trois tranches de 2 000 mots de suite sont faites de passages déjà écrits : pour moitié dans la réflexion, à 95 % dans le texte ou les arguments d'un appel, car un fichier peut se répéter. Une réflexion est aussi coupée au-delà de 350 000 octets. Le tour finit par `looped` : seul le début est gardé, les appels sont abandonnés, et le modèle est relancé deux fois au plus, avec un effort `low`.
9. **Appel écrit en texte** : il n'est pas exécuté, une note le remplace dans l'historique, et le modèle est relancé une fois.
10. **Panne du modèle** : un flux cassé, ou fermé sans marque de fin, est relancé (`restarted`). Les surcharges sont réessayées cinq fois, en respectant `Retry-After` jusqu'à deux minutes. Si le run s'arrête, le texte déjà écrit reste dans la conversation.
11. **Cause de fin** : `run_finished` la donne (`answer`, `length`, `looped`, `step_limit`, `loop`, `text_call`) et `audit.jsonl` la garde, erreurs et annulations comprises.

Chaque requête au modèle finie ou en échec, sous-agents et résumés compris, ajoute une ligne à `calls/AAAA-MM.jsonl` (`calls.rs`). Ce format est lu par des outils extérieurs : y ajouter des champs, ne pas en renommer.

## Contexte

La fenêtre vient du serveur local (`server.ctx`) ou du profil API actif
(`context_window`). Le budget du prompt vaut `fenêtre - réponse - 512`, où la
réponse réservée est plafonnée au quart de la fenêtre. Avant chaque requête :

- les messages plus vieux que les 10 000 derniers tokens sont allégés ensemble
  (`context/cuts.rs`), dès que cela libère 40 000 tokens ou évite un résumé : pas plus
  souvent, pour garder le cache. Une fois ce cache expiré (`Config::cache_life` : 5 minutes
  pour Claude et les services où le cache se demande, 24 heures pour DeepSeek, une heure
  ailleurs, jamais en local), 10 000 tokens suffisent. L'historique affiché ne change pas :
  - un long résultat garde son début et sa fin, son texte entier va dans `result-<id>.txt`,
    dans les pièces jointes de la session ;
  - les longs textes des arguments (un fichier écrit par `write_file`) gardent leur début,
    l'appel entier va dans `call-<id>.txt`. Un modèle qui recopierait ce texte coupé dans
    un nouvel appel voit cet appel refusé (`holds_cut_text`) ;
  - une lecture de fichier disparaît quand le fichier a changé depuis, ou quand les mêmes
    lignes ont été relues plus bas. Seuls comptent les messages déjà allégés : le rendu
    reste le même d'une étape à l'autre ;
- quand les messages occupent 85 % de la place laissée par le système et les
  outils, les plus anciens sont résumés, même au milieu d'un long tour. Les 30 %
  les plus récents restent tels quels. Le résumé est stocké dans la session
  (`context_compacted`) et voyage dans un message, avec les demandes de
  l'utilisateur mot pour mot. Il est demandé à la suite de la conversation, que
  le serveur a déjà en cache, ou à part si elle ne tient plus. Un relevé fait par
  Agion (fichiers lus et modifiés, derniers appels, plan, dernières réponses) complète un
  résumé coupé et remplace un résumé raté. Avec `agent.compact_without_model`, il remplace
  tous les résumés, et aucune requête n'est faite ;
- si cela ne suffit pas, les tours complets les plus anciens ne sont pas
  envoyés, puis les vieux résultats et les longs arguments sont raccourcis
  (`context_trimmed`). L'historique stocké et affiché reste entier ;
- si le serveur refuse un prompt trop long, le budget est réduit, la
  conversation résumée et la requête renvoyée ;
- un résultat d'outil est plafonné à environ un tiers du budget.

Le budget s'arrête à `agent.context_limit` (300 000 tokens par défaut), même si la fenêtre du
modèle est plus grande : chaque étape relit toute la conversation. Claude Code reçoit
la même limite (`--autocompact`).

« Compact » (`compact_session`) résume à la demande, avec le modèle qui va
reprendre la conversation : le précédent n'a peut-être plus de crédit. Il lit au
plus 120 000 caractères, les plus longs messages étant coupés, et environ 8 000
tokens d'échanges récents restent tels quels. Le modèle actif ne change que si le
résumé a réussi. Un modèle de Claude Code l'écrit par une question à part
(`claude -p`, sans outils ni conversation gardée), puis repart de ce résumé dans
une nouvelle conversation de son côté. `agent.compact_without_model` vaut aussi ici,
pour toutes les connexions ; l'auto-compact des agents de l'ordinateur reste le leur.

Le comptage utilise `/tokenize` de llama.cpp, et une estimation prudente
(`caractères / 3 + 8`) pour les API. Le compte rendu par le serveur après chaque
réponse corrige cette estimation (`token_ratio` de la session).

Le message système ne change pas pendant une conversation : la date, l'espace de
travail et la mémoire sont joints au message de l'utilisateur, seulement quand
ils ont changé. Le cache de prompt du serveur reste ainsi valable.

Chaque service est aidé à le retrouver, selon ce qu'il documente (`llm.rs`) :

- Claude, par n'importe quel service : des marques `cache_control` sur le message système et
  sur les derniers messages. Avec une clé Anthropic, les requêtes partent au format
  Messages (`/messages`), le seul qui a ce cache ;
- Qwen et MiniMax reçoivent les mêmes marques chez les services qui les demandent
  (Alibaba, OpenRouter, Vercel) ;
- les autres (OpenAI, Mistral, Kimi, DeepSeek, Groq, Gemini…) ont un cache automatique :
  ils reçoivent `prompt_cache_key`, et l'en-tête de session d'OpenRouter ou de Vercel, pour
  retomber sur le même serveur ;
- un champ refusé est retiré et la requête renvoyée ;
- un serveur local garde son cache tout seul, et les agents de l'ordinateur gèrent le leur.

Une conversation peut être gardée en cache pendant une pause (`warm.rs`, bouton à côté du
model) : juste avant la fin de sa durée, elle est relue pour un mot.

- Claude Code : `--resume --fork-session --no-session-persistence` avec les options de la dernière
  exécution. Rien ne s'ajoute à la conversation, et toute action est refusée ;
- Claude par API et les services où le cache se demande : la dernière requête repart telle quelle,
  avec `max_tokens: 1`. Les caches automatiques et les autres agents ne sont pas concernés ;
- ce qu'il faut relire reste en mémoire : après un redémarrage d'Agion, il faut un message ;
- arrêt 4 heures après le dernier message, à une limite de dépense, après deux échecs, ou dès
  qu'une relecture montre que le cache était perdu (elle a coûté le prix fort, une fois) ;
- `Session::warmed_at` garde l'heure de la dernière relecture, pour `is_cold` et le minuteur.

## Outils

Un outil est une entrée `ToolSpec` dans `tools/catalog.rs` :

- son nom, sa description et son schéma JSON, tels que le modèle les voit ;
- son risque le plus élevé (`Read`, `Network`, `Write`, `Destructive`, `Shell`) ;
  `call_risk` dans `tools/mod.rs` le baisse pour les actions qui font moins (`git diff`) ;
- la capacité dont il dépend (`Requires` : Python, shell, web, sous-agents, navigateur…) ;
- le titre et les arguments qui forment le résumé affiché (« Lire « notes.md » ») ;
- les arguments qui sont des chemins, résolus par `PathGuard` avant toute approbation ;
- son exécuteur (`Blocking`, `Async`, ou `Agent` pour `delegate` et `ask_user`).

Deux outils gardent un processus entre les appels, arrêté après un temps sans
usage et à la fermeture : les serveurs de langage (`lsp.rs`) et le navigateur
(`tools/browser_session.rs`, piloté par le protocole DevTools). Chaque adresse
que le navigateur ouvre, redirections et cadres compris, passe par la même règle
que `fetch_url`. Les ressources d'une page (images, scripts) ne sont pas filtrées.

`ToolRegistry` en dérive les définitions envoyées au modèle, l'évaluation
avant approbation, l'exécution et la liste affichée dans les réglages.
L'interface n'a aucune table par outil : elle affiche le résumé et le risque
reçus du backend.

### Ajouter un outil

1. Écrire la fonction `fn(&ToolContext, &Value) -> Result<Value, String>`.
2. Ajouter son entrée dans `catalog::TOOLS`.
3. Ajouter un test d'exécution. `catalog_is_consistent` vérifie le reste.

## Serveur llama.cpp

Arguments générés :

```
-m <modèle> --host 127.0.0.1 --port <libre> -c <ctx> -np <slots>
-ngl <couches> [-t <threads>] [-fa 1] [-nr]
[-ctk q8_0 -ctv q8_0] [--lazy-mode on] [args supplémentaires]
```

`llama-server` est lancé avec `kill_on_drop`, stdout/stderr redirigés vers un fichier, puis `monitor` interroge `/health` toutes les 400 ms. Une génération de monitor est identifiée par un compteur : un arrêt ou un redémarrage invalide les anciennes boucles.

Le binaire est statique (pas de dépendance Homebrew) et recherché dans plusieurs emplacements, avec priorité à `AGION_LLAMA_SERVER`.

Chaque lancement écrit `server.json` (PID, port, jeton, modèle) et passe un alias unique `--alias agion-<jeton>` au serveur. Au démarrage suivant, Agion vérifie si ce PID est encore vivant et si sa ligne de commande contient le jeton ; si oui, il s'agit d'un serveur orphelin laissé par un crash et il est arrêté avant de relancer. Le plugin single-instance empêche deux applications de se disputer le même serveur. SIGTERM et Ctrl+C déclenchent un arrêt propre.

### Recherche par le sens

Le modèle d'embeddings (Granite Embedding 107M Multilingual, 121 Mo) tourne dans un second `llama-server --embeddings`, sur le processeur, lancé à la demande et arrêté après 5 minutes sans usage. `cleanup_stale` arrête aussi celui qu'un crash aurait laissé.

Les conversations sont découpées en passages de 700 caractères au plus. `search/index/<id>.bin` ne garde que leurs vecteurs et leurs empreintes, jamais le texte, et disparaît avec la conversation. Les scores ne séparent pas nettement ce qui est proche de ce qui ne l'est pas : l'interface montre donc ces résultats à part, sous « Sens proche ».

## Rendu des réponses

- `Diagram.tsx` et `Formula.tsx` chargent Mermaid et KaTeX au premier schéma ou à la première formule. Un schéma invalide reste affiché en code.
- Les polices de KaTeX ne sont jamais intégrées en `data:` (`vite.config.ts`) : la CSP les refuserait.
- `lib/speech.ts` lit une réponse avec la synthèse vocale de la WebView, et seulement les voix installées sur l'ordinateur : une voix en ligne enverrait le texte ailleurs.

## Langues

Le français écrit dans les composants est la clé de sa traduction : il n'y a pas d'identifiant à inventer.

- `scripts/i18n.mjs`, un plugin Vite, remplace à la compilation chaque texte présent dans `src/locales/en.json` par un appel qui choisit la langue. Une phrase coupée par des valeurs est un seul texte : « {0} fichiers modifiés ».
- Les phrases du backend arrivent en français et passent par `told()` à l'affichage, avec `src/locales/en.backend.json`. Une phrase inconnue reste en français.
- La langue est choisie au lancement (`ui.language`). Les dictionnaires ne sont chargés qu'en anglais.
- Restent en français : les prompts et les descriptions d'outils lus par le modèle, `audit.jsonl`, la page du téléphone, le menu de la barre et les notifications du système.

Après un nouveau texte dans l'interface, ajouter son anglais dans `en.json` : `i18n.test.ts` échoue tant qu'il manque.

## Empaquetage

- Tauri `externalBin` déclare `binaries/llama-server` : le binaire doit être nommé `llama-server-<triple>` (`.exe` sous Windows).
- `tauri.macos.conf.json` y ajoute `binaries/whisper-worker`, que `scripts/build-whisper.sh` compile avec un commit fixé de whisper.cpp. Son modèle n'est pas empaqueté : il arrive dans `voice/`, dans le dossier de données.
- `src-tauri/Info.plist` est fusionné dans celui de l'app. Sans `NSMicrophoneUsageDescription`, WKWebView retire `navigator.mediaDevices` et la dictée ne peut pas commencer.
- `scripts/build-llama.sh` / `.ps1` compilent `BUILD_SHARED_LIBS=OFF`, `LLAMA_CURL=OFF`, `LLAMA_OPENSSL=OFF`, Metal activé sur macOS, et copient le binaire au bon nom.
- Un contournement crée des assets d'UI factices : le fork valide une UI même avec `LLAMA_BUILD_UI=OFF`. Agion fournit sa propre interface.
- La CI construit les deux plateformes et publie les artefacts.

### Publier une version

1. Changer la version dans `package.json`, `src-tauri/Cargo.toml` et `src-tauri/tauri.conf.json`.
2. Pousser le tag `v<version>`. Le tag et `tauri.conf.json` doivent dire la même chose, sinon `latest.json` n'est pas publié.

Les mises à jour automatiques demandent le secret GitHub `TAURI_SIGNING_PRIVATE_KEY` : le contenu de la clé créée avec `npx tauri signer generate -w ~/.tauri/agion.key`. `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` ne sert que si la clé a un mot de passe. Sans ce secret, la version sort avec ses installateurs, mais les Agion installés ne la voient pas. **Garde une copie de la clé** : perdue, plus aucune version installée ne pourra se mettre à jour.

`scripts/app-build.mjs` ne crée les fichiers signés que si la clé est là. Sur macOS, `finalize-macos.sh` refait l'archive après la signature de l'app. Le travail `update` de `build.yml` réunit ensuite les signatures dans `latest.json` (`scripts/latest-json.mjs`).

#### Signature des installateurs

Cette clé-là prouve à Agion qu'une mise à jour vient bien de nous. Elle ne dit rien au système : pour que macOS et Windows ouvrent l'app sans avertissement, il faut en plus un certificat de chacun. Sans les secrets ci-dessous, la version sort quand même, avec une signature ad hoc sur macOS et aucune sous Windows.

| Secret GitHub | Contenu |
|---|---|
| `MACOS_SIGN_IDENTITY` | Le nom du certificat : `Developer ID Application: Nom (ÉQUIPE)` |
| `MACOS_CERTIFICATE`, `MACOS_CERTIFICATE_PASSWORD` | Ce certificat exporté en `.p12`, puis encodé en base64, et son mot de passe |
| `MACOS_NOTARY_KEY`, `MACOS_NOTARY_KEY_ID`, `MACOS_NOTARY_ISSUER` | La clé App Store Connect (`.p8`) qui sert à la notarisation, son identifiant et celui de l'émetteur |
| `WINDOWS_SIGN_COMMAND` | La commande qui signe un fichier, `%1` à la place de son chemin. `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET` et `AZURE_TENANT_ID` lui sont transmis s'ils existent |

Le certificat « Developer ID Application » demande un compte Apple Developer payant. Sur un Mac où il est déjà dans le trousseau, `MACOS_SIGN_IDENTITY="…" npm run app:build` suffit pour signer ; `MACOS_NOTARY_KEY` est alors le chemin du fichier `.p8`.

`finalize-macos.sh` signe chaque programme de l'intérieur vers l'extérieur avec le hardened runtime, puis fait notariser l'app et le DMG. `Agion.entitlements` donne à l'app le micro et le pilotage d'autres apps par les commandes de l'agent. `Python.entitlements` laisse le Python embarqué charger les paquets que l'utilisateur ajoute, qui ne portent pas notre signature.

## Cross-build Windows

Le `.exe` et l'installateur Windows sont produits depuis macOS sans machine
Windows :

- `release/Dockerfile` : conteneur `linux/amd64` (Rust, cargo-xwin, MinGW posix,
  Node, Tauri CLI, NSIS) ;
- `release/windows.sh` : `llama-server.exe` statique (MinGW, OpenMP off, patch
  ciblé du bloc de throttling absent des headers MinGW), frontend, application
  Tauri via `cargo-xwin`, puis installateur NSIS (`release/installer.nsi`) ;
- `release/build-windows.sh` : orchestration Docker et caches.

Le CLI Tauri Linux ne sait pas produire de NSIS : l'application est compilée avec
`--no-bundle`, puis empaquetée par NSIS. L'installateur est per-user, inclut
WebView2, `agion.exe` et `llama-server.exe`.

## Tests

- unités Rust (`npm run test:rust`) : chemins, symlinks, outils, SSE, trimming, arguments serveur, approbations, coffre des clés, réponses prouvées, dialogue avec les autres agents ;
- frontend (`npm test`) : composants avec Vitest, dictionnaires compris, puis `tsc --noEmit` et build Vite ;
- `evals/` : l'agent sur de vraies tâches, seul ou comparé à d'autres ;
- end-to-end manuel/CI optionnel : `AGION_TEST_SERVER` + test `live_agent_reads_a_file`, qui appelle réellement Olala et vérifie l'utilisation de `read_file`.
