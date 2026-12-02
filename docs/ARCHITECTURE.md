# Architecture d'Agion

## Vue d'ensemble

Agion est une application Tauri 2 :

- **frontend** React 18 + TypeScript + Vite, rendu dans la WebView système ;
- **backend** Rust, seul à parler au système de fichiers, au réseau et au processus `llama-server` ;
- **sidecar** `llama-server` compilé depuis le fork `llama.cpp-olala`, empaqueté avec l'application.

Le backend expose des commandes `invoke` et pousse des événements (`agion://agent`, `agion://server`) vers la WebView.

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

1. scan peu profond de `Téléchargements`, `Bureau`, `Documents`, `~/Models`,
   `~/models` et du dossier `models/` d'Agion ;
2. sélection selon la plateforme (bf16/Metal sur macOS, q5/q6 sur Windows) ;
3. lien physique vers `app_data/models/` (copie si le volume diffère) ;
4. application de réglages sûrs (`-ngl 0` pour un modèle quantifié, cache KV
   q8_0, mode faible RAM si la RAM est limitée) ;
5. sauvegarde de la config, puis démarrage normal du serveur.

C'est ce qui rend le zip de distribution autonome : le `.gguf` est posé à côté
de l'installateur, l'app le trouve au premier lancement, puis le dossier extrait
peut être supprimé (le lien physique conserve les données).

### Un message

```
send_message(session_id, content)
  ├─ vérifie qu'aucune génération n'est en cours
  ├─ ajoute le message utilisateur, persiste
  ├─ crée un AtomicBool d'annulation
  └─ spawn run_agent(...)

run_agent
  loop
    ├─ trim_history(messages, budget)
    ├─ POST /v1/chat/completions (stream=true, tools)
    ├─ émet les deltas (contenu / raisonnement)
    ├─ reçoit tool_calls
    ├─ pour chaque appel :
    │    ├─ assess(risque, résumé)
    │    ├─ approbation éventuelle (oneshot + événement)
    │    ├─ exécute l'outil dans spawn_blocking ou en async
    │    ├─ ajoute un message `tool` et persiste
    │    └─ émet ToolFinished + Message
    └─ répète tant qu'il reste des tool_calls et des étapes
```

### Annulation

`cancel_run` positionne le drapeau partagé. `stream_chat` vérifie le drapeau toutes les 250 ms ; l'abandon du flux coupe la génération côté serveur. Une approbation en attente est refusée.

## Modules Rust

| Module | Rôle |
|---|---|
| `lib.rs` | builder Tauri, plugins, auto-start, arrêt à la fermeture |
| `state.rs` | `AppState`, chemins, chargement config/sessions |
| `config.rs` | schéma des préférences, normalisation, découverte GGUF |
| `commands.rs` | commandes IPC, `TauriHost` (émission, approbations, audit) |
| `agent.rs` | boucle agent, prompt système, garde-fous, hôte abstrait |
| `llm.rs` | client HTTP SSE, accumulation des `tool_calls` |
| `sessions.rs` | messages, budget de contexte, persistance atomique |
| `tools/` | registre, schémas JSON, implémentations |
| `security.rs` | `PathGuard` et confinement |
| `server.rs` | `ServerManager`, arguments, health-check, logs |
| `events.rs` | types d'événements et statut serveur |
| `audit.rs` | écriture JSONL |
| `main.rs` | point d'entrée |

## Contrat IPC

### Commandes principales

| Commande | Arguments | Retour |
|---|---|---|
| `get_config` / `save_config` | — / `config` | `Config` |
| `get_app_info` | — | version, chemins, binaire, statut |
| `list_models` / `model_info` | — / `path` | candidats / info |
| `server_start` / `server_stop` / `server_restart` | — | `ServerStatus` |
| `server_status` / `server_logs` | — / `limit` | statut / texte |
| `list_sessions` / `create_session` / `get_session` | — / — / `id` | sessions |
| `delete_session` / `rename_session` | `id` / `id,title` | — / session |
| `send_message` | `sessionId`, `content` | — |
| `cancel_run` | `sessionId` | — |
| `resolve_approval` | `callId`, `allow` | — |
| `get_audit_tail` | `limit` | texte |
| `export_session` | `id` | JSON |

Les arguments Rust `snake_case` sont exposés en `camelCase` côté JavaScript par Tauri.

### Événements

`AgentEvent` est une union étiquetée `type` :

`run_started`, `step`, `delta`, `message`, `tool_started`, `approval_request`, `approval_resolved`, `tool_finished`, `context_trimmed`, `run_finished`, `error`.

`ServerStatus` : `stopped | starting | running | error`, port, modèle, PID, contexte, binaire, journal.

## Boucle agent et garde-fous

Le modèle Olala 7A1B est petit et peut :

- produire un contenu final **et** un `tool_call` dans le même message ;
- répéter des appels identiques ;
- enchaîner des outils différents alors qu'il a déjà la réponse.

Garde-fous :

1. **Cache d'appels** — signature `nom + JSON(arguments)`. Un appel identique réutilise le résultat et renvoie `already_done: true`.
2. **Deux appels identiques** → outils désactivés pour le tour suivant.
3. **Réponse répétée** — si le contenu normalisé est identique au précédent, la réponse est considérée finale : les `tool_calls` sont ignorés et retirés de l'historique.
4. **Dernière étape** — au nombre maximum d'étapes, les outils sont désactivés et le prompt demande une réponse finale. Si le modèle répond quand même par un appel, le contenu est conservé et la boucle s'arrête.
5. **Historique cohérent** — les messages `assistant.tool_calls` finalisés sans exécution sont nettoyés pour ne pas laisser d'appel sans résultat.

## Contexte

Le contexte est un budget en tokens approximé (`chars / 3 + 8` par message). Avant chaque requête :

- le budget vaut `ctx serveur - max_tokens - 512` ;
- les **tours complets** les plus anciens ne sont plus envoyés au modèle, jamais un demi-tour ;
- le dernier tour utilisateur est toujours conservé ;
- l'historique complet reste stocké et affiché ; un événement `context_trimmed` prévient l'interface.

Olala est récurrent : il ne peut pas décaler son contexte. Un prompt plus long que `-c` échoue donc côté serveur ; l'application affiche l'erreur.

## Outils

Chaque outil déclare :

- un schéma JSON (`tools/mod.rs`) ;
- un niveau de risque (`Read`, `Network`, `Write`, `Destructive`, `Shell`) ;
- une évaluation (`assess`) qui résout les chemins *avant* l'approbation et produit un résumé lisible ;
- une exécution qui renvoie un JSON `{ok:true,result}` ou `{ok:false,error}`.

Les sorties sont plafonnées (`max_tool_output_chars`, 24 000 par défaut) : au-delà, un objet `truncated/preview` valide est renvoyé.

### Ajouter un outil

1. Ajouter le schéma dans `ToolRegistry::definitions`.
2. Ajouter le risque et le résumé dans `assess`.
3. Ajouter la branche d'exécution et l'implémentation.
4. Mettre à jour `TOOL_META` dans `src/components/ToolCard.tsx`.
5. Ajouter un test de chemin et un test d'exécution.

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

## Empaquetage

- Tauri `externalBin` déclare `binaries/llama-server` : le binaire doit être nommé `llama-server-<triple>` (`.exe` sous Windows).
- `scripts/build-llama.sh` / `.ps1` compilent `BUILD_SHARED_LIBS=OFF`, `LLAMA_CURL=OFF`, `LLAMA_OPENSSL=OFF`, Metal activé sur macOS, et copient le binaire au bon nom.
- Un contournement crée des assets d'UI factices : le fork valide une UI même avec `LLAMA_BUILD_UI=OFF`. Agion fournit sa propre interface.
- La CI construit les deux plateformes et publie les artefacts.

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

- unités Rust : chemins, symlinks, outils, SSE, trimming, arguments serveur, politiques d'approbation ;
- frontend : `tsc --noEmit` + build Vite ;
- end-to-end manuel/CI optionnel : `AGION_TEST_SERVER` + test `live_agent_reads_a_file`, qui appelle réellement Olala et vérifie l'utilisation de `read_file`.
