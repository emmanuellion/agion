import { useSyncExternalStore } from "react";
import { plural } from "../../lib/format";
import { told } from "../../lib/i18n";
import { remoteState, setRemote, watchRemote } from "../../lib/remote";
import { ServerPicker } from "./ServerPicker";
import { SignIn } from "./SignIn";

/** Beside the interface, when it is in a browser: what the server asks, and how the connection goes. */
export function Remote() {
  const { lost, asked, sending, error } = useSyncExternalStore(watchRemote, remoteState);
  const close = () => setRemote({ asked: null });
  const files = plural(sending, "fichier");

  return (
    <>
      {asked?.kind === "sign-in" && <SignIn key={asked.url} url={asked.url} onClose={close} />}
      {asked && asked.kind !== "sign-in" && (
        <ServerPicker
          kind={asked.kind}
          extensions={asked.extensions}
          onAnswer={(path) => {
            close();
            asked.answer(path);
          }}
        />
      )}
      {(lost || sending > 0 || error) && (
        <div className="remote-status" role="status">
          {lost
            ? "Connexion au serveur perdue. Agion réessaie, et le travail en cours continue là-bas."
            : sending > 0
              ? `Envoi vers le serveur : ${files}…`
              : told(error!)}
          {!lost && sending === 0 && (
            <button type="button" className="link" onClick={() => setRemote({ error: null })}>
              Fermer
            </button>
          )}
        </div>
      )}
    </>
  );
}
