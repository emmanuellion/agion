import type { ReactNode } from "react";
import { Check, CircleAlert, CircleHelp } from "lucide-react";
import type { Proof } from "../../lib/types";
import { cn } from "../../lib/format";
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

/** Under an answer that says it checked: what the journal of the conversation has of it. */
export function Proofs({ proofs }: { proofs: Proof[] }) {
  return (
    <ul className="proofs" aria-label="Ce que montre le journal">
      {proofs.map((proof, index) => {
        const { kind, state, claim, said, unseen = [], failed } = proof;
        const doubt = ["stale", "failed", "missing"].includes(state) || !!failed || !!unseen.length;
        const Icon = doubt ? CircleAlert : state === "held" ? Check : CircleHelp;
        return (
          <li key={index} className={cn("proofs__line", doubt && "is-doubt")} title={claim}>
            <Icon size={14} aria-hidden />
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
