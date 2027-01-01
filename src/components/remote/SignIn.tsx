import { useState, type FormEvent } from "react";
import { errorMessage } from "../../lib/api";
import { finishSignIn } from "../../lib/remote";
import { Dialog } from "../ui/Dialog";

/**
 * Signs in to a service for the server. The service sends the browser back to an
 * address only the server can reach: the user brings it the address.
 */
export function SignIn({ url, onClose }: { url: string; onClose: () => void }) {
  const [address, setAddress] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const safe = /^https?:/i.test(url);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await finishSignIn(address);
      onClose();
    } catch (cause) {
      setError(errorMessage(cause));
      setBusy(false);
    }
  };

  return (
    <Dialog label="Se connecter au service" onClose={onClose} className="remote-dialog">
      <h2>Se connecter au service</h2>
      <ol className="sign-in__steps">
        <li>
          {safe ? (
            <a href={url} target="_blank" rel="noopener noreferrer">
              Ouvre la page de connexion
            </a>
          ) : (
            "Adresse de connexion refusée."
          )}
        </li>
        <li>Donne ton accord. La dernière page ne s'affiche pas, c'est normal.</li>
        <li>Copie l'adresse de cette dernière page et colle-la ici.</li>
      </ol>
      <form onSubmit={(event) => void submit(event)}>
        <label className="field">
          <span className="field__label">Adresse de la dernière page</span>
          <input
            value={address}
            spellCheck={false}
            autoComplete="off"
            placeholder="http://127.0.0.1:…"
            onChange={(event) => setAddress(event.target.value)}
          />
        </label>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <div className="dialog__actions">
          <button type="button" className="button" onClick={onClose}>
            Annuler
          </button>
          <button
            type="submit"
            className="button button--primary"
            disabled={busy || !address.trim()}
          >
            Terminer la connexion
          </button>
        </div>
      </form>
    </Dialog>
  );
}
