# Sessions entre ordinateurs, pont vers le serveur

Le serveur (VPS) garde les sessions. Il ne fait rien d'autre : ni agent, ni dépôt, ni clé API, ni
connexion Claude Code. Agion travaille toujours depuis un ordinateur.

## Sur le serveur

Un utilisateur dédié, `agion-sync`, enfermé dans son répertoire (`ChrootDirectory`), qui n'a que SFTP
(`ForceCommand internal-sftp`) : pas de terminal, pas de redirection. Chaque ordinateur a sa clé.

```
sessions/<id>/head.<n>     une version : JSON, <n> sur 10 chiffres. La plus grande est la bonne.
sessions/<id>/data/<sha>   messages (en morceaux), pièces jointes, images, nommés par leur SHA-256
sessions/<id>/lock         l'ordinateur qui fait travailler l'agent, et jusqu'à quand
trash/<id>~<ms>/           supprimée : effacée pour de bon 30 jours après
```

Une version est écrite en dernier, par une création exclusive : si deux ordinateurs partent de la
version 7, un seul crée `head.0000000008`. L'autre garde la sienne sous un nouveau nom.

## Dans Agion

| Fichier | Rôle |
| --- | --- |
| `sync/store.rs` | `Store` : lire, écrire, créer sans écraser, lister, renommer, supprimer |
| `sync/link.rs`, `sync/sftp.rs` | `Store` par SFTP, sur le `ssh` du système ; clé de cet ordinateur |
| `sync/portable.rs` | une session sans ce qui n'est vrai que sur un ordinateur, et le retour |
| `sync.rs` | quoi envoyer, quoi recevoir, conflits, verrou, corbeille |
| `commands/sync.rs` | ce que demande la page « Serveur » |
| `passage.rs`, `commands/passage.rs` | le pont : `ssh-agent` à part, pour une session et une durée |
| `commands/resume.rs` | estimation et conseil avant de reprendre une session lourde |

Règles :

- une session reçue passe par l'état de l'app, sous son verrou, jamais pendant que son agent travaille ;
- deux versions qui ont chacune leurs messages sont gardées toutes les deux ;
- une session n'est retirée ici que si elle est dans la corbeille du serveur et n'a pas changé ici ;
- sans réseau, Agion marche comme avant et envoie plus tard.

Évènements pour l'interface : `agion://sync` (état), `agion://sessions` (ids reçus, retirés ou
dupliqués), `agion://passage` (état du pont).
