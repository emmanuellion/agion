import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "../../lib/api";
import { Dialog } from "../ui/Dialog";

/** Asked by the backend when Agion is quit while conversations work, then the wait for their end. */
export function QuitDialog({ onError }: { onError: (cause: unknown) => void }) {
  /** Conversations at work when the question came; null without a question. */
  const [count, setCount] = useState<number | null>(null);
  const [waiting, setWaiting] = useState(false);

  useEffect(() => {
    const subscription = listen<number>("agion://quit", (event) => setCount(event.payload));
    return () => void subscription.then((unlisten) => unlisten());
  }, []);

  const answer = (choice: "now" | "when_done" | "cancel") => {
    setCount(null);
    setWaiting(choice === "when_done");
    void api.answerQuit(choice).catch((cause) => {
      setWaiting(false);
      onError(cause);
    });
  };

  if (count !== null) {
    const several = count > 1;
    const title = several
      ? `${count} sessions travaillent encore. Quitter quand même ?`
      : "Une session travaille encore. Quitter quand même ?";
    return (
      <Dialog label={title} onClose={() => answer("cancel")} className="confirm confirm--quit">
        <h2>{title}</h2>
        <p>
          Quitter maintenant arrête le travail en cours. Ce qui est déjà fait est gardé, et tu
          pourras le relancer depuis la conversation.
        </p>
        <div className="dialog__actions">
          <button type="button" className="button" onClick={() => answer("cancel")}>
            Annuler
          </button>
          <button type="button" className="button button--danger" onClick={() => answer("now")}>
            Quitter
          </button>
          <button
            type="button"
            className="button button--primary"
            onClick={() => answer("when_done")}
            data-autofocus
          >
            {several ? "Quitter quand elles ont fini" : "Quitter quand elle a fini"}
          </button>
        </div>
      </Dialog>
    );
  }
  if (!waiting) return null;
  return (
    <div className="toast quit-wait" role="status">
      <span className="toast__message">Agion quittera quand tout sera fini.</span>
      <button type="button" className="toast__action" onClick={() => answer("cancel")}>
        Rester ouvert
      </button>
    </div>
  );
}
