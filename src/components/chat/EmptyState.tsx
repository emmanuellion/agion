const STARTERS = [
  {
    label: "Ranger mes fichiers",
    text: "Liste les fichiers de mon espace de travail et propose un rangement par thème.",
  },
  {
    label: "Résumer un document",
    text: "Résume le document le plus récent de mon espace de travail en dix lignes.",
  },
  {
    label: "Faire une veille",
    text: "Cherche les nouveautés de llama.cpp de ce mois-ci et cite tes sources.",
  },
];

function greeting(hour = new Date().getHours()): string {
  return hour >= 5 && hour < 18 ? "Bonjour" : "Bonsoir";
}

/** Shown above the composer while the conversation is empty. */
export function EmptyState({ workspace }: { workspace: string }) {
  return (
    <div className="empty">
      <h2>{greeting()}, par quoi on commence ?</h2>
      <p>
        L'agent travaille dans <code>{workspace}</code> et demande ton accord avant d'écrire ou de
        supprimer.
      </p>
    </div>
  );
}

/** Ready-made requests, under the composer of an empty conversation. */
export function Starters({ onPick }: { onPick: (text: string) => void }) {
  return (
    <div className="starters">
      <ul>
        {STARTERS.map((starter) => (
          <li key={starter.label}>
            <button type="button" onClick={() => onPick(starter.text)} title={starter.text}>
              {starter.label}
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
