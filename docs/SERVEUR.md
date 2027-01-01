# Agion sur un serveur

Une tâche planifiée ne part que si Agion tourne. Sur un petit serveur (VPS), il tourne tout
le temps : ton ordinateur peut être éteint. C'est le même Agion, sans fenêtre, et son interface
s'ouvre dans ton navigateur : tu y crées et modifies tes tâches, lis les conversations et suis
le travail en cours.

## Installer

Il faut Debian 12 ou plus, ou Ubuntu 22.04 ou plus, avec 2 Go de mémoire. Sur le serveur :

```bash
curl -fLO "https://github.com/emmanuellion/agion/releases/latest/download/agion-serveur-linux-$(uname -m).tar.gz"
tar xzf agion-serveur-linux-*.tar.gz
sudo ./agion-serveur/install.sh
```

Relancer ces trois commandes avec une version plus récente met Agion à jour, en gardant tout. Une
réponse en cours au moment de la mise à jour est arrêtée.

## Ouvrir l'interface

Agion n'écoute que sur le serveur lui-même : rien n'est ouvert sur internet. **N'ouvre pas son
port et ne le mets pas derrière un nom de domaine public** : qui a la clé d'accès peut lancer des
commandes sur le serveur.

### Par SSH

Sur ton ordinateur, en laissant la commande ouverte :

```bash
ssh -N -L 18791:127.0.0.1:18791 utilisateur@adresse-du-serveur
```

Puis ouvre l'adresse affichée par `sudo agion adresse` sur le serveur. Le navigateur retient la clé.

### Par Tailscale

[Tailscale](https://tailscale.com) relie tes appareils dans un réseau privé, sans tunnel à relancer.
Une fois installé sur le serveur et sur ton ordinateur, sur le serveur :

```bash
sudo tailscale serve --bg 18791
```

Ouvre l'adresse `https://…ts.net` affichée et donne la clé d'accès, ou l'adresse entière donnée par
`sudo agion adresse`. N'utilise pas `tailscale funnel`, qui publie sur internet.

## Commandes

| Commande | Effet |
|---|---|
| `sudo agion adresse` | affiche l'adresse à ouvrir, avec la clé d'accès |
| `sudo agion nouvelle-cle` | change la clé ; les navigateurs déjà reliés la redemandent |
| `sudo agion python` | prépare de nouveau Python, par exemple après une mise à jour d'Ubuntu |
| `sudo systemctl restart agion` | redémarre Agion |
| `sudo journalctl -u agion` | ce qu'il a dit au démarrage |
| `sudo ./agion-serveur/install.sh --desinstaller` | retire Agion et garde ses données |

Les données sont dans `/var/lib/agion/.local/share/com.agion.app`.

## L'heure des tâches

Une tâche « à 9 h » part à 9 h **du serveur**, souvent réglé sur UTC. Pour l'heure de Paris :

```bash
sudo timedatectl set-timezone Europe/Paris && sudo systemctl restart agion
```

## Ce qui s'ajoute

**Le navigateur de l'agent**, pour ouvrir une page et la voir. Il installe Chrome (Chromium sur
Debian), environ 400 Mo :

```bash
sudo ./agion-serveur/install.sh --navigateur
```

**GitHub**, pour les tâches lancées par une pull request ou une CI en échec :

```bash
sudo -u agion -i gh auth login
```

**Un model local** : `llama-server` est fourni, sans carte graphique. Il faut la mémoire du model
et un processeur AVX2 (x86) ou ARMv8.2. Sur un petit VPS, un model distant répond bien plus vite.

**Les serveurs MCP** qui se lancent par `npx` ou `uvx` demandent Node.js ou uv sur le serveur.

## Claude Code et Codex

Ils s'installent et se connectent avec l'utilisateur d'Agion. Pour Claude Code :

```bash
sudo -u agion -i
curl -fsSL https://claude.ai/install.sh | bash
~/.local/bin/claude     # puis /login
```

## Sécurité

- Agion tourne avec l'utilisateur `agion`, sans droits d'administration.
- Avec la sandbox, active d'origine, les commandes de l'agent n'écrivent que dans le dossier de
  travail et n'ont pas de réseau ([bubblewrap](https://github.com/containers/bubblewrap)). Elles ne
  voient ni les autres programmes, ni la clé d'accès, ni celle qui chiffre les API keys.
- Les API keys sont chiffrées sur le disque (AES-256-GCM). La clé est dans un fichier à part,
  `vault.key`, lisible par le seul utilisateur `agion` : cela protège une copie des réglages, pas un
  serveur dont quelqu'un aurait pris le contrôle.

## Limites

- Une page montrée par « Aperçu en direct », ou un site lancé par l'agent, tourne sur le serveur.
  Pour les voir, ajoute leur port au tunnel : `-L 18792:127.0.0.1:18792` pour la première page
  montrée, `-L 5173:127.0.0.1:5173` pour un site. L'aperçu donne le port à ajouter.
- La dictée et le contrôle de l'ordinateur ne sont pas fournis.
- Claude Code et Codex ne sont pas retenus par la sandbox d'Agion : leurs commandes ont les droits de
  l'utilisateur `agion`, et peuvent lire ses fichiers, clés comprises. Garde leurs validations.
- Une nouvelle version ne s'annonce pas : relance l'installation pour mettre à jour.
- Par SSH, garde moins de six onglets ouverts : le navigateur limite les connexions par adresse.
- Les conversations du serveur et celles de ton ordinateur sont séparées.

## Construire

Sur Linux, avec Node.js, Rust, cmake et `libwebkit2gtk-4.1-dev` : `./scripts/linux/build.sh`. L'archive
arrive dans `release/`.
