const SUGGESTIONS = [
  "Liste les fichiers de mon espace de travail et propose un rangement par thème.",
  "Résume le document le plus récent de mon espace de travail en dix lignes.",
  "Cherche les nouveautés de llama.cpp de ce mois-ci et cite tes sources.",
];

export function EmptyState({
  workspace,
  onPick,
}: {
  workspace: string;
  onPick: (text: string) => void;
}) {
  return (
    <div className="empty">
      <h2>Par quoi on commence ?</h2>
      <p>
        L'agent lit et modifie les fichiers de <code>{workspace}</code>, cherche sur le web et
        te demande ton accord avant d'écrire ou de supprimer.
      </p>
      <ul className="empty__suggestions">
        {SUGGESTIONS.map((text) => (
          <li key={text}>
            <button type="button" onClick={() => onPick(text)}>
              {text}
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
