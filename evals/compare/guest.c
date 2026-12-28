/* Chargée dans agion-eval seulement. macOS refuse un bac à sable dans un autre : au lieu
   d'enfermer agion-eval, on ajoute nos interdits au profil de chaque programme qu'il lance.
   Le bac à sable d'Agion reste le sien ; nos règles viennent après, et la dernière gagne.
   BANC_RULES : ce qui est caché. BANC_NETWORK : le réseau de ce qu'Agion lance hors bac à sable. */
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define SANDBOX "/usr/bin/sandbox-exec"
static char *rules, *network;

__attribute__((constructor)) static void start(void) {
  const char *r = getenv("BANC_RULES"), *n = getenv("BANC_NETWORK");
  if (!r || !n) abort();
  rules = strdup(r), network = strdup(n);
  /* Pas dans les programmes lancés : ils sont déjà dans un bac à sable. */
  unsetenv("DYLD_INSERT_LIBRARIES"), unsetenv("BANC_RULES"), unsetenv("BANC_NETWORK");
}

static char **enclosed(const char *path, char *const argv[]) {
  int count = 0;
  while (argv[count]) count++;
  char **made = calloc(count + 6, sizeof *made), *profile = NULL;
  int own = !strcmp(path, SANDBOX) && count > 2 && !strcmp(argv[1], "-p");
  if (own) asprintf(&profile, "%s\n%s", argv[2], rules);
  else asprintf(&profile, "(version 1)\n(allow default)\n%s\n%s", rules, network);
  if (!made || !profile) abort();
  int at = 0;
  made[at++] = SANDBOX, made[at++] = "-p", made[at++] = profile;
  if (!own) made[at++] = "--", made[at++] = (char *)path;
  for (int i = own ? 3 : 1; i < count; i++) made[at++] = argv[i];
  return made;
}

/* Le relecteur : Claude Code sans outils, qui doit lire son compte. */
static int apart(const char *path) {
  const char *name = strrchr(path, '/');
  return !strcmp(name ? name + 1 : path, "claude");
}

static int guest_spawn(pid_t *p, const char *path, const posix_spawn_file_actions_t *f, const posix_spawnattr_t *a, char *const argv[], char *const envp[]) {
  if (apart(path)) return posix_spawn(p, path, f, a, argv, envp);  /* Agion donne son chemin entier. posix_spawnp reviendrait ici sans fin. */
  return posix_spawn(p, SANDBOX, f, a, enclosed(path, argv), envp);
}
static int guest_execve(const char *path, char *const argv[], char *const envp[]) { return apart(path) ? execve(path, argv, envp) : execve(SANDBOX, enclosed(path, argv), envp); }
static int guest_execvp(const char *path, char *const argv[]) { return apart(path) ? execv(path, argv) : execv(SANDBOX, enclosed(path, argv)); }

#define SWAP(new, old) __attribute__((used, section("__DATA,__interpose"))) static const struct { const void *n, *o; } swap_##old = {(const void *)new, (const void *)old}
SWAP(guest_spawn, posix_spawn);
SWAP(guest_spawn, posix_spawnp);
SWAP(guest_execve, execve);
SWAP(guest_execvp, execvp);
