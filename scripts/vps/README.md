# Synchronisation des sessions vers un VPS

Ces scripts configurent un compte **agion-sync** sur un VPS Debian/Ubuntu :
uniquement SFTP, enfermé dans un chroot, sans mot de passe, sans terminal et sans
redirection de port. Chaque ordinateur a sa propre clé `ssh-ed25519`.

À lancer **en root** sur le VPS. Aucune donnée d'Agion n'est envoyée pendant
l'installation.

## Installer

Copier la clé publique affichée par Agion, puis :

```bash
sudo bash installer.sh 'ssh-ed25519 AAAA... nom-de-l-ordinateur'
```

Pour un deuxième ordinateur, relancer avec sa clé : les clés s'ajoutent, une
seule ligne par ordinateur (même nom = la clé est remplacée, sans doublon).
Pour voir ce qui serait fait sans rien modifier :

```bash
sudo bash installer.sh --montrer 'ssh-ed25519 AAAA... nom-de-l-ordinateur'
```

À la fin, l'empreinte SHA256 de la clé d'hôte ed25519 du serveur est affichée :
vérifiez-la dans Agion avant la première synchronisation.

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

Remplacez `VPS` par l'adresse du serveur et `PORT` par son port SSH :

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
cet ordinateur n'est pas installée : relancez `installer.sh` avec sa clé.

## Retirer un ordinateur

```bash
sudo bash retirer.sh --cle 'nom-de-l-ordinateur'
```

Seule cette clé est enlevée ; le compte et les sessions restent.

## Revenir en arrière

Retirer tout l'accès (le dossier `/srv/agion-sync` et les sessions sont **gardés**) :

```bash
sudo bash retirer.sh
```

Pour aussi effacer les sessions, avec confirmation tapée `EFFACER` :

```bash
sudo bash retirer.sh --effacer-les-sessions
```

Pour prévisualiser : `sudo bash retirer.sh --montrer`.
