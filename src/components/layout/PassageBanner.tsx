import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { ShieldAlert } from "lucide-react";
import { api, errorMessage } from "../../lib/api";
import type { PassageStatus } from "../../lib/types";

/** Stays above everything while an agent can reach the server, with the way to stop it. */
export function PassageBanner({
  sessions,
  onError,
}: {
  sessions: { id: string; title: string }[];
  onError: (message: string) => void;
}) {
  const [open, setOpen] = useState<PassageStatus["open"]>(null);
  const [now, setNow] = useState(() => Date.now());
  const [closing, setClosing] = useState(false);

  useEffect(() => {
    let told = false;
    const show = (status: PassageStatus) => {
      told = true;
      setNow(Date.now());
      setOpen(status.open);
    };
    const subscription = listen<PassageStatus>("agion://passage", (event) => show(event.payload));
    // The window may have been reloaded while it was open.
    api.getPassage().then(
      (status) => !told && show(status),
      () => undefined,
    );
    return () => {
      told = true;
      void subscription.then((unlisten) => unlisten());
    };
  }, []);

  const left = open ? open.until - now : 0;
  // Next whole minute, and the very end. No timer while it is closed.
  useEffect(() => {
    if (left <= 0) return;
    const timer = window.setTimeout(() => setNow(Date.now()), left % 60_000 || 60_000);
    return () => window.clearTimeout(timer);
  }, [left]);

  if (!open || left <= 0) return null;
  const minutes = Math.ceil(left / 60_000);
  const title = sessions.find(({ id }) => id === open.session_id)?.title;

  const close = async () => {
    setClosing(true);
    try {
      setOpen((await api.closePassage()).open);
    } catch (cause) {
      onError(errorMessage(cause));
    }
    setClosing(false);
  };

  return (
    <div className="passage-banner" role="region" aria-label="Pont vers le serveur">
      <ShieldAlert size={14} aria-hidden />
      <span className="passage-banner__text">
        {`Pont ouvert vers le serveur pour « ${title || "Conversation sans titre"} »`}
      </span>
      <span className="passage-banner__left">{`${minutes} min restantes`}</span>
      <button type="button" onClick={() => void close()} disabled={closing}>
        Fermer le pont
      </button>
    </div>
  );
}
