import { useState, type FormEvent } from "react";
import { told } from "../../lib/i18n";
import { connect, keyIn } from "../../lib/remote";

/** The door of an Agion on a server: asks for its access key. */
export function AccessKey({ refused, onOpen }: { refused: string | null; onOpen: () => void }) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(refused);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await connect(keyIn(text));
      onOpen();
    } catch (cause) {
      setError(String(cause));
      setBusy(false);
    }
  };

  return (
    <main className="remote-key">
      <form onSubmit={(event) => void submit(event)}>
        <h1>Agion</h1>
        <p>Cet Agion tourne sur un serveur. Donne sa clé d'accès pour l'ouvrir.</p>
        <label className="field">
          <span className="field__label">Clé d'accès</span>
          <input
            type="password"
            value={text}
            autoFocus
            autoComplete="current-password"
            spellCheck={false}
            onChange={(event) => setText(event.target.value)}
          />
        </label>
        <p className="hint">
          Sur le serveur, la commande <code>sudo agion adresse</code> affiche l'adresse complète,
          clé comprise.
        </p>
        {error && (
          <p className="form-error" role="alert">
            {told(error)}
          </p>
        )}
        <button type="submit" className="button button--primary" disabled={busy || !text.trim()}>
          Ouvrir Agion
        </button>
      </form>
    </main>
  );
}
