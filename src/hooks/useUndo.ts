import { useCallback } from "react";
import type { BackupInfo, Message, Session } from "../lib/types";
import { api, errorMessage } from "../lib/api";
import { told } from "../lib/i18n";
import { undoOf, type Undo } from "../lib/work";
import type { Confirmation } from "../components/ui/ConfirmDialog";

/** The ways back: one operation, a whole request, or the conversation itself. */
export function useUndo(
  toast: (kind: "error" | "success", text: string) => void,
  confirm: (question: Confirmation) => void,
  changed: () => void,
) {
  const undo = useCallback(async () => {
    try {
      toast("success", await api.undoLast());
      changed();
    } catch (cause) {
      toast("error", errorMessage(cause));
    }
  }, [toast, changed]);

  /** Undoes one operation of the history, asking first when later ones touched the same files. */
  const undoBackup = useCallback(
    (entry: BackupInfo) => {
      const run = () =>
        api
          .undoBackup(entry.id)
          .then((message) => {
            toast("success", told(message));
            changed();
          })
          .catch((cause) => toast("error", errorMessage(cause)));
      if (entry.later.length === 0) return void run();
      confirm({
        title: "Annuler cette modification ?",
        body: `Des modifications plus récentes touchent les mêmes fichiers : ${entry.later.join(", ")}. Annuler « ${told(entry.label)} » écrasera ce qu'elles ont fait.`,
        confirmLabel: "Annuler quand même",
        danger: true,
        onConfirm: () => void run(),
      });
    },
    [toast, confirm, changed],
  );

  /** Checkpoint: the conversation and its files as they were before a message, given back to edit. */
  const rewind = async (
    id: string,
    message: Message,
    after: (session: Session) => Promise<unknown>,
  ) => {
    let undo: Undo;
    try {
      undo = undoOf(await api.listBackups(), id, message.created_at, Infinity);
    } catch (cause) {
      return toast("error", errorMessage(cause));
    }
    const { entries, partial, overwrites } = undo;
    const goBack = async () => {
      try {
        // The files first: if one fails, the conversation still tells what was done.
        for (const entry of entries) await api.undoBackup(entry.id);
        await after(await api.rewindSession(id, message.id));
        toast("success", "Retour effectué. Ton message est dans la zone de saisie.");
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
      changed();
    };
    confirm({
      title: "Revenir à ce message ?",
      body: [
        "Ce message et tout ce qui suit quittent la conversation, sans retour possible. Le texte revient dans la zone de saisie.",
        entries.length > 0 &&
          "Les fichiers modifiés depuis reviennent à leur état d'avant. Ce que tu y as changé toi-même depuis est perdu aussi.",
        overwrites &&
          "Une autre conversation a modifié les mêmes fichiers depuis : ses changements partent avec.",
        partial &&
          "Ce qu'une commande a changé, ou un fichier trop gros pour être sauvegardé, reste en place.",
      ]
        .filter(Boolean)
        .join(" "),
      confirmLabel: "Revenir ici",
      danger: true,
      onConfirm: () => void goBack(),
    });
  };

  /** Undoes what a request did to the files, the latest operation first. */
  const undoWork = useCallback(
    ({ entries, partial, overwrites }: Undo) => {
      const undoAll = async () => {
        try {
          for (const entry of entries) await api.undoBackup(entry.id);
          toast(
            "success",
            partial
              ? "Fichiers remis comme avant. Ce qu'une commande a changé reste en place."
              : "Fichiers remis comme avant.",
          );
        } catch (cause) {
          toast("error", errorMessage(cause));
        }
        changed();
      };
      confirm({
        title: "Annuler ces modifications ?",
        body: [
          "Les fichiers reviennent à leur état d'avant ta demande. Ce que tu y as changé toi-même depuis est perdu aussi.",
          overwrites &&
            "Une autre demande a modifié les mêmes fichiers depuis : ses changements partent avec.",
          partial &&
            "Ce qu'une commande a changé, ou un fichier trop gros pour être sauvegardé, reste en place.",
        ]
          .filter(Boolean)
          .join(" "),
        confirmLabel: "Annuler les modifications",
        danger: true,
        onConfirm: () => void undoAll(),
      });
    },
    [toast, confirm, changed],
  );
  return { undo, undoBackup, undoWork, rewind };
}
