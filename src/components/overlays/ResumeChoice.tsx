import { formatNumber } from "../../lib/format";
import type { ResumeAdvice } from "../../lib/types";
import { formatMoney } from "../../lib/usage";
import { Dialog } from "../ui/Dialog";

/** What waits for the choice. */
export interface Resumed {
  id: string;
  advice: ResumeAdvice;
  go: () => void;
  /** Nothing is sent: what was written comes back. */
  giveUp: () => void;
}

/** Before the first message to a heavy conversation that comes from another computer. */
export function ResumeChoice({
  advice,
  onChoose,
  onClose,
}: {
  advice: ResumeAdvice;
  onChoose: (choice: "shorten" | "summarise" | "whole") => void;
  onClose: () => void;
}) {
  const { device, tokens, shortened, summary_tokens, cost, currency } = advice;
  const saved = Math.round((1 - shortened / tokens) * 100);
  const title = "Compacter avant de continuer ?";
  return (
    <Dialog label={title} onClose={onClose} className="confirm resume-choice">
      <h2>{title}</h2>
      <p>
        {`Cette conversation vient de « ${device} ». L'envoyer en entier coûte environ ${formatNumber(tokens)} tokens dès le premier message. Tout l'historique reste lisible, quel que soit ton choix.`}
      </p>
      <div className="resume-choice__list">
        <button type="button" onClick={() => onChoose("shorten")} data-autofocus>
          <strong>Compacter sans model (recommandé)</strong>
          <span>
            {`Gratuit et immédiat. Environ ${formatNumber(shortened)} tokens, soit ${saved} % de moins.`}
          </span>
        </button>
        <button type="button" onClick={() => onChoose("summarise")}>
          <strong>Compacter avec le model</strong>
          <span>
            {cost === null
              ? `Le model écrit un résumé, plus précis. Il lit et écrit environ ${formatNumber(summary_tokens)} tokens, au prix de ta connexion.`
              : `Le model écrit un résumé, plus précis. Coût : environ ${formatMoney(cost, currency)} pour ${formatNumber(summary_tokens)} tokens.`}
          </span>
        </button>
        <button type="button" onClick={() => onChoose("whole")}>
          <strong>Continuer en entier</strong>
          <span>{`Environ ${formatNumber(tokens)} tokens au premier message.`}</span>
        </button>
      </div>
      <div className="dialog__actions">
        <button type="button" className="button" onClick={onClose}>
          Annuler l'envoi
        </button>
      </div>
    </Dialog>
  );
}
