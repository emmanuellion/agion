import type { ReactNode } from "react";
import { CircleAlert } from "lucide-react";
import type { Proof } from "../../lib/types";
import { told } from "../../lib/i18n";

const NAMES: Record<Proof["kind"], string> = {
  tests: "Tests",
  build: "Build",
  analysis: "Lint et types",
  page: "Navigateur",
  look: "Vérification",
  tried: "Essai",
};

/** What the journal shows, never that the claim is true: a test may look at something else. */
function shown({ kind, state, command, changed = [] }: Proof): ReactNode {
  const files = changed.join(", ");
  const vague = kind === "look" || kind === "tried";
  switch (state) {
    case "held":
      return (
        <>
          <code>{command}</code> a réussi, et rien n'a changé depuis
        </>
      );
    case "stale":
      return vague ? (
        `rien n'a été relu ni lancé depuis la modification de ${files}`
      ) : (
        <>
          <code>{command}</code> date d'avant la modification de {files}
        </>
      );
    case "failed":
      return (
        <>
          <code>{command}</code> a échoué la dernière fois
        </>
      );
    case "unclear":
      return (
        <>
          <code>{command}</code> a été lancé, mais son résultat n'est pas lisible
        </>
      );
    case "missing":
      return vague
        ? "aucune action de l'agent ne le montre"
        : "aucune commande de ce type n'a été lancée";
  }
}

/** What the journal contradicts, or does not have. */
const inDoubt = ({ state, unseen = [], failed }: Proof) =>
  ["stale", "failed", "missing"].includes(state) || !!failed || unseen.length > 0;

/** Under an answer that says it checked: what the journal does not show. Nothing when it does. */
export function Proofs({ proofs }: { proofs: Proof[] }) {
  const doubts = proofs.filter(inDoubt);
  if (doubts.length === 0) return null;
  return (
    <ul className="proofs" aria-label="Ce que le journal ne montre pas">
      {doubts.map((proof, index) => {
        const { kind, state, claim, said, unseen = [], failed } = proof;
        return (
          <li key={index} className="proofs__line" title={claim}>
            <CircleAlert size={14} aria-hidden />
            <div>
              <strong>{NAMES[kind]}</strong> : {shown(proof)}
              {state !== "held" && (
                <span className="proofs__more">La réponse dit : « {claim} »</span>
              )}
              {said && <span className="proofs__more">{told(said)}</span>}
              {unseen.length > 0 && (
                <span className="proofs__more">
                  {unseen.join(", ")} : ce nombre n'apparaît dans aucun résultat de la conversation
                </span>
              )}
              {failed && (
                <span className="proofs__more">
                  <code>{failed}</code> a échoué
                </span>
              )}
            </div>
          </li>
        );
      })}
    </ul>
  );
}
