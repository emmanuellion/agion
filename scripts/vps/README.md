# Synchronisation des sessions vers un VPS

Ces scripts configurent un compte **agion-sync** sur un VPS Debian/Ubuntu :
uniquement SFTP, enfermé dans un chroot, sans mot de passe, sans terminal et sans
redirection de port. Chaque ordinateur a sa propre clé `ssh-ed25519`.

## Installer

Sur le serveur, en une ligne :

```bash
curl -fsSL https://raw.githubusercontent.com/emmanuellion/agion/main/scripts/vps/installer.sh | sudo bash
```

Le script demande la clé publique de l'ordinateur, affichée par Agion dans **Réglages, Serveur**. Cette
page donne aussi la ligne avec la clé déjà dedans :

```bash
curl -fsSL https://raw.githubusercontent.com/emmanuellion/agion/main/scripts/vps/installer.sh | sudo bash -s -- 'ssh-ed25519 AAAA... nom-de-l-ordinateur'
```

Il finit par l'adresse, le port et l'empreinte du serveur. Recopie les deux premiers dans Agion, clique
sur « Tester la connexion » et vérifie que l'empreinte est la même avant d'activer la synchronisation.

Pour un autre ordinateur, relance la ligne avec sa clé : les clés s'ajoutent, une par ordinateur. Le
même nom remplace la clé d'avant.

- Voir ce qui serait fait, sans rien changer : ajoute `--montrer` après `bash -s --`.
- En anglais : ajoute `--en` après `bash -s --`.
- Connecté en root sur un serveur sans `sudo` : enlève ce mot de la ligne.
- Lire le script avant de le lancer : [installer.sh](installer.sh).

## Ce que chaque réglage interdit

| Réglage | Effet |
| --- | --- |
| `ChrootDirectory /srv/agion-sync` | Le compte ne voit que ce dossier ; `/srv/agion-sync` appartient à `root:root` en `0755` (exigence de sshd), et `sessions` à `agion-sync` en `0700`. |
| `ForceCommand internal-sftp -u 0077` | Aucune commande shell : uniquement le sous-système SFTP ; les fichiers créés sont en `0600`, les dossiers en `0700`. |
| `AuthorizedKeysFile /etc/ssh/agion-sync.keys` | Les clés sont centralisées dans un fichier `root:root 0644`, une par ordinateur, chacune préfixée par `restrict`. |
| `AuthenticationMethods publickey`, `PasswordAuthentication no`, `KbdInteractiveAuthentication no` | Clé uniquement : pas de mot de passe, pas d'authentification interactive. Le compte a `*` comme mot de passe et `/usr/sbin/nologin`. |
| `DisableForwarding yes`, `AllowTcpForwarding no`, `AllowStreamLocalForwarding no`, `X11Forwarding no`, `AllowAgentForwarding no`, `PermitTunnel no` | Pas de tunnel, pas de port forwarding, pas de transfert de l'agent SSH ni de X11. |
| `PermitTTY no`, `PermitUserRC no`, `MaxSessions 4` | Pas de terminal, pas de fichier de configuration utilisateur, peu de sessions simultanées. |
| `Match all` | Referme le bloc `Match User agion-sync` pour ne pas toucher aux autres comptes. |

La configuration est placée dans `/etc/ssh/sshd_config.d/agion-sync.conf`. Le
script vérifie que `/etc/ssh/sshd_config` contient bien `Include` vers ce
dossier et qu'aucun `AllowUsers`/`AllowGroups`/`DenyUsers` ne bloque le compte ;
sinon il s'arrête avec un message clair sans rien modifier. Il valide avec
`sshd -t` **avant** de recharger (`systemctl reload ssh`, jamais `restart`, pour
laisser les connexions ouvertes intactes) et restaure le fichier précédent si
la validation échoue.

## Vérifier depuis un ordinateur

Remplace `VPS` par l'adresse du serveur et `PORT` par son port SSH :

```bash
ssh -p PORT -i ~/.ssh/agion-key -o IdentitiesOnly=yes agion-sync@VPS
# → « This service allows sftp connections only. » : terminal refusé

ssh -p PORT -i ~/.ssh/agion-key -o IdentitiesOnly=yes -L 9000:127.0.0.1:9000 -N agion-sync@VPS
# → « administratively prohibited » : redirection refusée

sftp -P PORT -i ~/.ssh/agion-key -o IdentitiesOnly=yes agion-sync@VPS
sftp> pwd
# → / : ce « / » est le dossier /srv/agion-sync, rien au-dessus n'est visible
sftp> ls
# → sessions
```

Si `ssh` demande un mot de passe ou si `Permission denied` apparaît, la clé de
cet ordinateur n'est pas installée : relance la ligne d'installation avec sa clé.

## Retirer un ordinateur

```bash
curl -fsSL https://raw.githubusercontent.com/emmanuellion/agion/main/scripts/vps/retirer.sh | sudo bash -s -- --cle 'nom-de-l-ordinateur'
```

Seule cette clé est enlevée ; le compte et les conversations restent.

## Revenir en arrière

Retirer tout l'accès, en **gardant** les conversations dans `/srv/agion-sync` :

```bash
curl -fsSL https://raw.githubusercontent.com/emmanuellion/agion/main/scripts/vps/retirer.sh | sudo bash
```

Pour les effacer aussi, ajoute `-s -- --effacer-les-sessions` : le script demande de taper `EFFACER`.
Pour voir ce qui serait fait : `-s -- --montrer`.
