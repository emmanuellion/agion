import type { AppInfo, Config, ServerStatus } from "./types";
import { activeModelName, activeProfile } from "./format";

export interface Readiness {
  /** Why nothing can be sent, null when it can. */
  blocked: string | null;
  notice: { text: string; action: string; run: () => void } | null;
}

/** True when the chosen provider has no usable model to talk to. */
export function isModelMissing(config: Config | null, appInfo: AppInfo | null): boolean {
  const usesApi = config?.model.provider === "api";
  const profile = config ? activeProfile(config) : undefined;
  return usesApi
    ? !(profile?.base_url && profile.model)
    : !config?.model_path || appInfo?.model?.exists === false;
}

/** Why a conversation with these settings cannot send, null when it can, and how to fix it. */
export function readiness(
  own: Config,
  {
    config,
    server,
    appInfo,
  }: { config: Config; server: ServerStatus | null; appInfo: AppInfo | null },
  fix: {
    openModels: () => void;
    loadModel: (path: string) => void;
    openServer: () => void;
    startServer: () => void;
  },
): Readiness {
  const usesApi = own.model.provider === "api";
  const settings = { action: "Ouvrir les réglages", run: fix.openModels };
  if (usesApi && !activeProfile(own)) {
    return {
      blocked: "Choisis un autre model pour écrire",
      notice: { text: "La connexion de cette conversation n'existe plus.", ...settings },
    };
  }
  if (!usesApi && own.model_path && own.model_path !== config.model_path) {
    const model = own.model_path;
    return {
      blocked: "Charge son model, ou choisis-en un autre, pour écrire",
      notice: {
        text: `Cette conversation utilise ${activeModelName(own)}, qui n'est pas chargé.`,
        action: "Charger ce model",
        run: () => fix.loadModel(model),
      },
    };
  }
  if (isModelMissing(own, appInfo)) {
    return usesApi
      ? {
          blocked: "Complète le profil API dans les réglages pour écrire",
          notice: {
            text: "Le profil API est incomplet : il manque l'adresse ou le model.",
            ...settings,
          },
        }
      : {
          blocked: "Choisis un model dans les réglages pour écrire",
          notice: { text: "Aucun model local n'est sélectionné.", ...settings },
        };
  }
  // An unloaded model comes back with the message itself.
  if (usesApi || server?.state === "running") return { blocked: null, notice: null };
  if (server?.state === "starting")
    return { blocked: "Le model charge, encore un instant", notice: null };
  const blocked = server?.unloaded ? null : "Démarre le serveur local pour écrire";
  if (server?.state === "error") {
    const text = "Le serveur local s'est arrêté sur une erreur.";
    return {
      blocked,
      notice: { text, action: "Voir le détail", run: fix.openServer },
    };
  }
  if (server?.state === "stopped") {
    const text = "Le serveur local est arrêté.";
    return { blocked, notice: { text, action: "Démarrer le serveur", run: fix.startServer } };
  }
  return { blocked, notice: null };
}
