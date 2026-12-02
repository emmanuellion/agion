//! The tool catalog: one entry per tool, in the order the model sees them.

use serde_json::{json, Value};

use super::Group::{Agent, Code, Documents, Files, Memory, Search, Web};
use super::Handler::{Async, Blocking};
use super::Requires::{Nothing, Python, Shell, Subagents, WebFetch, WebSearch};
use super::Risk::{Destructive, Network, Read, Write};
use super::{
    artifact, browser, diagnostics, document, files, git, office, patch, project, python, shell,
    str_arg, str_or, test_runner, u64_or, web, Handler, Risk, ToolContext, ToolSpec,
};

const CWD: Option<(&str, &str)> = Some(("cwd", "dans"));

pub(super) static TOOLS: &[ToolSpec] = &[
    // ----- Files
    ToolSpec {
        name: "list_dir",
        group: Files,
        risk: Read,
        requires: Nothing,
        title: "Lister",
        subject: Some("path"),
        also: None,
        paths: &["path"],
        description: "Liste le contenu d'un dossier. Passe le chemin donné par l'utilisateur tel quel, absolu ou relatif à l'espace de travail. depth 2 ou 3 montre les sous-dossiers.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Dossier à lister. Défaut : l'espace de travail."},
                    "depth": {"type": "integer", "description": "Profondeur, 1 par défaut", "minimum": 1, "maximum": 3},
                    "include_hidden": {"type": "boolean", "description": "Inclure les fichiers cachés"}
                }
            })
        },
        handler: Blocking(files::list_dir),
    },
    ToolSpec {
        name: "read_file",
        group: Files,
        risk: Read,
        requires: Nothing,
        title: "Lire",
        subject: Some("path"),
        also: None,
        paths: &["path"],
        description: "Lit un fichier texte. Pour un fichier long, lis par tranches avec offset et limit (lignes numérotées à partir de 1). Pour un PDF ou un fichier Office, utilise read_document.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Chemin du fichier"},
                    "offset": {"type": "integer", "description": "Première ligne à lire", "minimum": 1},
                    "limit": {"type": "integer", "description": "Nombre de lignes, 2000 par défaut", "minimum": 1, "maximum": 5000}
                },
                "required": ["path"]
            })
        },
        handler: Blocking(files::read_file),
    },
    ToolSpec {
        name: "write_file",
        group: Files,
        risk: Write,
        requires: Nothing,
        title: "Écrire",
        subject: Some("path"),
        also: None,
        paths: &["path"],
        description: "Crée un fichier ou remplace tout son contenu. Les dossiers parents sont créés. Pour changer une partie d'un fichier existant, utilise edit_file.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Chemin du fichier"},
                    "content": {"type": "string", "description": "Contenu complet du fichier"},
                    "create_parents": {"type": "boolean", "description": "Créer les dossiers manquants, vrai par défaut"},
                    "overwrite": {"type": "boolean", "description": "Remplacer un fichier existant, vrai par défaut"}
                },
                "required": ["path", "content"]
            })
        },
        handler: Blocking(files::write_file),
    },
    ToolSpec {
        name: "edit_file",
        group: Files,
        risk: Write,
        requires: Nothing,
        title: "Modifier",
        subject: Some("path"),
        also: None,
        paths: &["path"],
        description: "Remplace un passage exact dans un fichier texte. Lis le fichier avant. old_string doit être copié à l'identique et n'apparaître qu'une fois : ajoute des lignes de contexte s'il est ambigu, ou passe replace_all.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Chemin du fichier"},
                    "old_string": {"type": "string", "description": "Texte exact à remplacer"},
                    "new_string": {"type": "string", "description": "Texte de remplacement"},
                    "replace_all": {"type": "boolean", "description": "Remplacer toutes les occurrences"}
                },
                "required": ["path", "old_string", "new_string"]
            })
        },
        handler: Blocking(files::edit_file),
    },
    ToolSpec {
        name: "apply_patch",
        group: Files,
        risk: Write,
        requires: Nothing,
        title: "Appliquer un patch",
        subject: None,
        also: CWD,
        paths: &["cwd"],
        description: "Applique un patch au format unifié (---, +++, @@), sur un ou plusieurs fichiers. Le patch est vérifié avant d'être appliqué. Pratique pour modifier plusieurs fichiers d'un coup.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "patch": {"type": "string", "description": "Patch unifié"},
                    "cwd": {"type": "string", "description": "Dossier racine du patch. Défaut : l'espace de travail."}
                },
                "required": ["patch"]
            })
        },
        handler: Async(|ctx, args| Box::pin(patch::run(ctx, args))),
    },
    ToolSpec {
        name: "make_dir",
        group: Files,
        risk: Write,
        requires: Nothing,
        title: "Créer le dossier",
        subject: Some("path"),
        also: None,
        paths: &["path"],
        description: "Crée un dossier, avec ses parents.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Dossier à créer"},
                    "recursive": {"type": "boolean", "description": "Créer les parents, vrai par défaut"}
                },
                "required": ["path"]
            })
        },
        handler: Blocking(files::make_dir),
    },
    ToolSpec {
        name: "move_path",
        group: Files,
        risk: Write,
        requires: Nothing,
        title: "Déplacer",
        subject: Some("source"),
        also: Some(("destination", "vers")),
        paths: &["source", "destination"],
        description: "Déplace, renomme ou copie (copy) un fichier ou un dossier. Échoue si la destination existe, sauf avec overwrite.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "source": {"type": "string", "description": "Chemin actuel"},
                    "destination": {"type": "string", "description": "Nouveau chemin"},
                    "copy": {"type": "boolean", "description": "Copier au lieu de déplacer"},
                    "overwrite": {"type": "boolean", "description": "Remplacer la destination si elle existe"}
                },
                "required": ["source", "destination"]
            })
        },
        handler: Blocking(files::move_path),
    },
    ToolSpec {
        name: "delete_path",
        group: Files,
        risk: Destructive,
        requires: Nothing,
        title: "Supprimer",
        subject: Some("path"),
        also: None,
        paths: &["path"],
        description: "Envoie un fichier ou un dossier à la corbeille. permanent le supprime sans corbeille : ne l'utilise que si l'utilisateur le demande.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Fichier ou dossier à supprimer"},
                    "permanent": {"type": "boolean", "description": "Suppression définitive"}
                },
                "required": ["path"]
            })
        },
        handler: Blocking(files::delete_path),
    },
    ToolSpec {
        name: "undo_last",
        group: Files,
        risk: Write,
        requires: Nothing,
        title: "Annuler la dernière modification",
        subject: None,
        also: None,
        paths: &[],
        description: "Annule la dernière modification de fichier faite par un outil. À n'utiliser que si l'utilisateur le demande.",
        parameters: || json!({"type": "object", "properties": {}}),
        handler: Blocking(|ctx, _| {
            crate::backup::undo_last(&ctx.data_dir).map(|message| json!({"message": message}))
        }),
    },
    // ----- Search
    ToolSpec {
        name: "find_files",
        group: Search,
        risk: Read,
        requires: Nothing,
        title: "Chercher des fichiers",
        subject: Some("pattern"),
        also: Some(("path", "dans")),
        paths: &["path"],
        description: "Trouve des fichiers ou des dossiers par motif glob, par exemple **/*.md ou src/**/test_*. Le motif est relatif à path.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "pattern": {"type": "string", "description": "Motif glob relatif à path"},
                    "path": {"type": "string", "description": "Dossier de départ. Défaut : l'espace de travail."},
                    "kind": {"type": "string", "description": "Type recherché", "enum": ["any", "file", "dir"]},
                    "max_results": {"type": "integer", "description": "Nombre maximum de résultats", "minimum": 1, "maximum": 500}
                },
                "required": ["pattern"]
            })
        },
        handler: Blocking(files::find_files),
    },
    ToolSpec {
        name: "search_text",
        group: Search,
        risk: Read,
        requires: Nothing,
        title: "Chercher",
        subject: Some("query"),
        also: Some(("path", "dans")),
        paths: &["path"],
        description: "Cherche une expression régulière ou un texte exact dans les fichiers. Renvoie le fichier, la ligne et le texte. Le bon outil quand tu connais le mot ou le nom à trouver.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "Expression régulière ou texte"},
                    "path": {"type": "string", "description": "Fichier ou dossier de départ. Défaut : l'espace de travail."},
                    "glob": {"type": "string", "description": "Filtre de noms de fichiers, par exemple *.rs"},
                    "case_sensitive": {"type": "boolean", "description": "Respecter la casse"},
                    "max_results": {"type": "integer", "description": "Nombre maximum de correspondances", "minimum": 1, "maximum": 200}
                },
                "required": ["query"]
            })
        },
        handler: Blocking(files::search_text),
    },
    ToolSpec {
        name: "project_search",
        group: Search,
        risk: Read,
        requires: Nothing,
        title: "Chercher dans le projet",
        subject: Some("query"),
        also: Some(("path", "dans")),
        paths: &["path"],
        description: "Classe les passages du projet par pertinence pour une question en langage courant. Le bon outil quand tu ne connais pas le mot exact. Renvoie des extraits avec chemin et ligne.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "Ce que tu cherches, en quelques mots"},
                    "path": {"type": "string", "description": "Dossier de départ. Défaut : l'espace de travail."},
                    "limit": {"type": "integer", "description": "Nombre d'extraits, 8 par défaut", "minimum": 1, "maximum": 20}
                },
                "required": ["query"]
            })
        },
        handler: Async(|ctx, args| Box::pin(project::search(ctx, args))),
    },
    // ----- Web
    ToolSpec {
        name: "web_search",
        group: Web,
        risk: Network,
        requires: WebSearch,
        title: "Rechercher sur le web",
        subject: Some("query"),
        also: None,
        paths: &[],
        description: "Cherche sur Internet. Renvoie titre, URL et extrait. Lis ensuite les pages utiles avec fetch_url et cite les URL dans ta réponse.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "Requête de recherche"},
                    "max_results": {"type": "integer", "description": "Nombre de résultats", "minimum": 1, "maximum": 10}
                },
                "required": ["query"]
            })
        },
        handler: Async(|ctx, args| Box::pin(web::search(ctx, args))),
    },
    ToolSpec {
        name: "fetch_url",
        group: Web,
        risk: Network,
        requires: WebFetch,
        title: "Lire la page",
        subject: Some("url"),
        also: None,
        paths: &[],
        description: "Télécharge une page web publique et renvoie son texte lisible. Les adresses locales ou privées sont refusées.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "url": {"type": "string", "description": "URL http ou https"},
                    "max_chars": {"type": "integer", "description": "Longueur maximale du texte, 12000 par défaut", "minimum": 500, "maximum": 50000}
                },
                "required": ["url"]
            })
        },
        handler: Async(|ctx, args| Box::pin(web::fetch(ctx, args))),
    },
    ToolSpec {
        name: "download_file",
        group: Web,
        risk: Write,
        requires: WebFetch,
        title: "Télécharger",
        subject: Some("url"),
        also: Some(("path", "vers")),
        paths: &["path"],
        description: "Enregistre un fichier public (PDF, image, archive, jeu de données) dans l'espace de travail, 50 Mo maximum. Enchaîne avec read_document pour lire un PDF téléchargé.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "url": {"type": "string", "description": "URL http ou https du fichier"},
                    "path": {"type": "string", "description": "Chemin de destination, nom de fichier compris"},
                    "overwrite": {"type": "boolean", "description": "Remplacer un fichier existant"}
                },
                "required": ["url", "path"]
            })
        },
        handler: Async(|ctx, args| Box::pin(web::download(ctx, args))),
    },
    ToolSpec {
        name: "browse",
        group: Web,
        risk: Network,
        requires: Nothing,
        title: "Ouvrir dans le navigateur",
        subject: Some("url"),
        also: None,
        paths: &[],
        description: "Rend une URL ou un fichier HTML local dans un navigateur sans fenêtre. screenshot affiche une capture à l'utilisateur, dom renvoie le HTML après exécution du JavaScript. Sert à vérifier une page que tu viens de produire.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "url": {"type": "string", "description": "URL http(s) ou chemin d'un fichier HTML"},
                    "action": {"type": "string", "enum": ["screenshot", "dom"], "description": "screenshot par défaut"},
                    "width": {"type": "integer", "description": "Largeur de la fenêtre, 1280 par défaut", "minimum": 320, "maximum": 3840},
                    "height": {"type": "integer", "description": "Hauteur de la fenêtre, 900 par défaut", "minimum": 240, "maximum": 2160}
                },
                "required": ["url"]
            })
        },
        handler: Async(|ctx, args| Box::pin(browser::run(ctx, args))),
    },
    // ----- Code
    ToolSpec {
        name: "git",
        group: Code,
        risk: Read,
        requires: Nothing,
        title: "Git",
        subject: Some("action"),
        also: CWD,
        paths: &["cwd"],
        description: "Consulte un dépôt Git sans le modifier : status, diff (staged pour l'index) ou log.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["status", "diff", "log"], "description": "Commande à lancer"},
                    "cwd": {"type": "string", "description": "Dossier du dépôt. Défaut : l'espace de travail."},
                    "staged": {"type": "boolean", "description": "Pour diff : montrer l'index au lieu du répertoire de travail"},
                    "limit": {"type": "integer", "description": "Pour log : nombre de commits, 20 par défaut", "minimum": 1, "maximum": 100}
                },
                "required": ["action"]
            })
        },
        handler: Async(|ctx, args| Box::pin(git::run(ctx, args))),
    },
    ToolSpec {
        name: "lsp_diagnostics",
        group: Code,
        risk: Read,
        requires: Nothing,
        title: "Diagnostiquer",
        subject: Some("path"),
        also: None,
        paths: &["path"],
        description: "Demande au serveur de langage (rust-analyzer, typescript-language-server, pyright, gopls ou clangd) les erreurs et avertissements d'un fichier source. À lancer après avoir modifié du code.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Fichier source à analyser"}
                },
                "required": ["path"]
            })
        },
        handler: Async(|ctx, args| Box::pin(crate::lsp::diagnostics(ctx, args))),
    },
    ToolSpec {
        name: "run_tests",
        group: Code,
        risk: Risk::Shell,
        requires: Shell,
        title: "Lancer les tests",
        subject: Some("command"),
        also: CWD,
        paths: &["cwd"],
        description: "Lance les tests du projet. Sans command, détecte npm, cargo ou pytest.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "cwd": {"type": "string", "description": "Dossier du projet. Défaut : l'espace de travail."},
                    "command": {"type": "string", "description": "Commande de test à utiliser à la place de la détection"},
                    "timeout_secs": {"type": "integer", "description": "Délai maximum, 300 par défaut", "minimum": 1, "maximum": 300}
                }
            })
        },
        handler: Async(|ctx, args| Box::pin(test_runner::run(ctx, args))),
    },
    ToolSpec {
        name: "diagnostics",
        group: Code,
        risk: Risk::Shell,
        requires: Shell,
        title: "Vérifier la compilation",
        subject: Some("command"),
        also: CWD,
        paths: &["cwd"],
        description: "Compile ou vérifie les types du projet (cargo check, tsc, compileall ou npm run build) et renvoie les erreurs.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "cwd": {"type": "string", "description": "Dossier du projet. Défaut : l'espace de travail."},
                    "command": {"type": "string", "description": "Commande à utiliser à la place de la détection"},
                    "timeout_secs": {"type": "integer", "description": "Délai maximum, 300 par défaut", "minimum": 1, "maximum": 300}
                }
            })
        },
        handler: Async(|ctx, args| Box::pin(diagnostics::run(ctx, args))),
    },
    ToolSpec {
        name: "run_command",
        group: Code,
        risk: Risk::Shell,
        requires: Shell,
        title: "Exécuter",
        subject: Some("command"),
        also: CWD,
        paths: &["cwd"],
        description: "Exécute une commande shell. Réservé à ce qu'aucun autre outil ne sait faire : ne l'utilise pas pour lire, écrire ou chercher des fichiers.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "command": {"type": "string", "description": "Commande à exécuter"},
                    "cwd": {"type": "string", "description": "Dossier d'exécution. Défaut : l'espace de travail."},
                    "timeout_secs": {"type": "integer", "description": "Délai maximum, 60 par défaut", "minimum": 1, "maximum": 300}
                },
                "required": ["command"]
            })
        },
        handler: Async(|ctx, args| Box::pin(shell::run(ctx, args))),
    },
    ToolSpec {
        name: "run_python",
        group: Code,
        risk: Risk::Shell,
        requires: Python,
        title: "Exécuter Python",
        subject: Some("purpose"),
        also: CWD,
        paths: &["cwd"],
        description: "Exécute un script Python 3.12 complet et renvoie stdout, stderr et le code de sortie. python-docx, openpyxl, python-pptx, Pillow et PyMuPDF sont installés. Sert à traiter des données, produire ou modifier des fichiers Office et des images.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "code": {"type": "string", "description": "Script Python complet"},
                    "purpose": {"type": "string", "description": "Ce que fait le script, en quelques mots. Affiché à l'utilisateur."},
                    "cwd": {"type": "string", "description": "Dossier d'exécution. Défaut : l'espace de travail."},
                    "timeout_secs": {"type": "integer", "description": "Délai maximum, 120 par défaut", "minimum": 1, "maximum": 300}
                },
                "required": ["code"]
            })
        },
        handler: Async(|ctx, args| Box::pin(python::run(ctx, args))),
    },
    ToolSpec {
        name: "python_setup",
        group: Code,
        risk: Risk::Shell,
        requires: Python,
        title: "Réparer l'environnement Python",
        subject: None,
        also: None,
        paths: &[],
        description: "Vérifie l'environnement Python et réinstalle les bibliothèques manquantes. À appeler seulement après un ModuleNotFoundError.",
        parameters: || json!({"type": "object", "properties": {}}),
        handler: Async(|ctx, _| Box::pin(python::setup(ctx))),
    },
    // ----- Documents
    ToolSpec {
        name: "read_document",
        group: Documents,
        risk: Read,
        requires: Python,
        title: "Lire le document",
        subject: Some("path"),
        also: None,
        paths: &["path"],
        description: "Extrait le texte d'un PDF, d'un document Word, d'un classeur Excel ou d'une présentation PowerPoint. Pour un long PDF, lis par plages de pages avec pages.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Fichier .pdf, .docx, .xlsx ou .pptx"},
                    "pages": {"type": "string", "description": "Pages, feuilles ou diapositives à lire, par exemple 1-5 ou 3. Défaut : tout."},
                    "max_chars": {"type": "integer", "description": "Longueur maximale du texte, 12000 par défaut", "minimum": 500, "maximum": 50000}
                },
                "required": ["path"]
            })
        },
        handler: Async(|ctx, args| Box::pin(document::read(ctx, args))),
    },
    ToolSpec {
        name: "office_create",
        group: Documents,
        risk: Write,
        requires: Python,
        title: "Créer le document",
        subject: Some("path"),
        also: None,
        paths: &["path"],
        description: "Crée un document Word, un classeur Excel ou une présentation PowerPoint simple à partir d'une structure. content vaut {sections:[{heading, paragraphs:[...]}]} pour docx, {sheets:[{name, rows:[[...]]}]} pour xlsx, {slides:[{title, bullets:[...]}]} pour pptx. Pour une mise en forme poussée, utilise run_python.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "format": {"type": "string", "enum": ["docx", "xlsx", "pptx"], "description": "Type de fichier"},
                    "path": {"type": "string", "description": "Chemin du fichier à créer"},
                    "title": {"type": "string", "description": "Titre du document ou de la première diapositive"},
                    "content": {"type": "object", "description": "Structure du contenu, selon le format"}
                },
                "required": ["format", "path", "content"]
            })
        },
        handler: Async(|ctx, args| Box::pin(office::create(ctx, args))),
    },
    ToolSpec {
        name: "inspect_artifact",
        group: Documents,
        risk: Read,
        requires: Python,
        title: "Contrôler",
        subject: Some("path"),
        also: None,
        paths: &["path"],
        description: "Contrôle un fichier que tu viens de produire (HTML, DOCX, XLSX, PPTX, PDF, image) : contenu, pages, formules, liens, images. Montre aussi un aperçu à l'utilisateur. Tu ne vois pas l'aperçu : ne commente pas l'apparence.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Fichier à contrôler"},
                    "max_pages": {"type": "integer", "description": "Pages ou diapositives à rendre, 4 par défaut", "minimum": 1, "maximum": 10}
                },
                "required": ["path"]
            })
        },
        handler: Async(|ctx, args| Box::pin(artifact::inspect(ctx, args))),
    },
    // ----- Memory
    ToolSpec {
        name: "remember",
        group: Memory,
        risk: Write,
        requires: Nothing,
        title: "Mémoriser",
        subject: Some("name"),
        also: None,
        paths: &[],
        description: "Enregistre un fait durable pour les prochaines conversations : préférence de l'utilisateur, décision, convention d'un projet. Jamais de mot de passe ni de clé.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "name": {"type": "string", "description": "Nom court et stable, par exemple style-de-code"},
                    "content": {"type": "string", "description": "Le fait à retenir, en quelques lignes"}
                },
                "required": ["name", "content"]
            })
        },
        handler: Blocking(remember),
    },
    ToolSpec {
        name: "recall",
        group: Memory,
        risk: Read,
        requires: Nothing,
        title: "Consulter la mémoire",
        subject: Some("query"),
        also: None,
        paths: &[],
        description: "Cherche dans les faits mémorisés. Sans query, liste tout.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "Texte recherché"},
                    "limit": {"type": "integer", "description": "Nombre de résultats, 5 par défaut", "minimum": 1, "maximum": 10}
                }
            })
        },
        handler: Blocking(recall),
    },
    ToolSpec {
        name: "forget",
        group: Memory,
        risk: Destructive,
        requires: Nothing,
        title: "Oublier",
        subject: Some("name"),
        also: None,
        paths: &[],
        description: "Supprime un fait mémorisé devenu faux ou inutile.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "name": {"type": "string", "description": "Nom du fait à supprimer"}
                },
                "required": ["name"]
            })
        },
        handler: Blocking(forget),
    },
    // ----- Agent
    ToolSpec {
        name: "update_plan",
        group: Agent,
        risk: Read,
        requires: Nothing,
        title: "Mettre le plan à jour",
        subject: None,
        also: None,
        paths: &[],
        description: "Tient la liste des étapes d'une tâche longue, affichée à l'utilisateur. Appelle-le au début d'un travail de trois étapes ou plus, puis à chaque étape terminée, en renvoyant toute la liste. Une seule étape in_progress à la fois. Inutile pour une question simple.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "items": {
                        "type": "array",
                        "description": "Toutes les étapes, dans l'ordre",
                        "items": {
                            "type": "object",
                            "properties": {
                                "text": {"type": "string", "description": "L'étape, en une phrase courte"},
                                "status": {"type": "string", "enum": ["pending", "in_progress", "done"]}
                            },
                            "required": ["text", "status"]
                        }
                    }
                },
                "required": ["items"]
            })
        },
        handler: Blocking(update_plan),
    },
    ToolSpec {
        name: "delegate",
        group: Agent,
        risk: Read,
        requires: Subagents,
        title: "Déléguer",
        subject: Some("task"),
        also: None,
        paths: &[],
        description: "Confie une recherche à un sous-agent qui travaille en lecture seule dans un contexte séparé et ne renvoie que sa conclusion. Utile pour explorer beaucoup de fichiers ou de pages sans remplir ton contexte. Le sous-agent ne connaît pas la conversation : donne-lui la question complète, les chemins utiles et le format de réponse attendu.",
        parameters: || {
            json!({
                "type": "object",
                "properties": {
                    "task": {"type": "string", "description": "La mission, complète et autonome"}
                },
                "required": ["task"]
            })
        },
        handler: Handler::Agent,
    },
];

fn remember(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let name = str_arg(args, "name")?;
    let content = str_arg(args, "content")?;
    crate::memory::remember(&ctx.data_dir, &name, &content).map(|entry| json!(entry))
}

fn recall(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let limit = u64_or(args, "limit", 5) as usize;
    crate::memory::recall(&ctx.data_dir, &str_or(args, "query", ""), limit)
        .map(|entries| json!({"entries": entries}))
}

fn forget(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    crate::memory::forget(&ctx.data_dir, &str_arg(args, "name")?)
        .map(|message| json!({"message": message}))
}

/// The plan lives in the conversation: the interface shows the latest call.
fn update_plan(_ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let items = args["items"].as_array().cloned().unwrap_or_default();
    if items.is_empty() || items.len() > 20 {
        return Err("le plan doit contenir entre 1 et 20 étapes".into());
    }
    let count = |status: &str| items.iter().filter(|item| item["status"] == status).count();
    if count("in_progress") > 1 {
        return Err("une seule étape peut être in_progress".into());
    }
    Ok(json!({
        "items": items,
        "done": count("done"),
        "total": items.len(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_counts_progress_and_rejects_two_active_steps() {
        let ctx = crate::tools::test_context(std::path::Path::new("."));
        let plan = update_plan(
            &ctx,
            &json!({"items": [
                {"text": "Lire", "status": "done"},
                {"text": "Écrire", "status": "in_progress"}
            ]}),
        )
        .unwrap();
        assert_eq!(plan["done"], 1);
        assert_eq!(plan["total"], 2);
        assert!(update_plan(
            &ctx,
            &json!({"items": [
                {"text": "a", "status": "in_progress"},
                {"text": "b", "status": "in_progress"}
            ]}),
        )
        .is_err());
    }
}
