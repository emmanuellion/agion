import type { ApprovalRequest } from "../../lib/types";
import { cn, prettyJson, riskLabel } from "../../lib/format";
import { Dialog } from "../ui/Dialog";

function DiffLines({ text, sign }: { text: string; sign: "+" | "-" }) {
  return (
    <>
      {text.split("\n").map((line, index) => (
        <div key={`${sign}${index}`} className={sign === "+" ? "diff__added" : "diff__removed"}>
          <span aria-hidden>{sign}</span>
          <code>{line}</code>
        </div>
      ))}
    </>
  );
}

/** What the call will do, in the most readable form its arguments allow. */
function Details({ request }: { request: ApprovalRequest }) {
  const args = (request.args && typeof request.args === "object" ? request.args : {}) as Record<
    string,
    unknown
  >;
  const text = (key: string) => (typeof args[key] === "string" ? (args[key] as string) : null);

  if (request.name === "edit_file" && text("old_string") !== null && text("new_string") !== null) {
    return (
      <div className="diff" aria-label="Modification proposée">
        <DiffLines text={text("old_string") ?? ""} sign="-" />
        <DiffLines text={text("new_string") ?? ""} sign="+" />
      </div>
    );
  }
  const body = text("patch") ?? text("command") ?? text("code") ?? text("content");
  return <pre className="approval__code">{body ?? prettyJson(request.args)}</pre>;
}

export function ApprovalDialog({
  request,
  onDecision,
}: {
  request: ApprovalRequest;
  onDecision: (allow: boolean) => void;
}) {
  const sensitive = request.risk === "destructive" || request.risk === "shell";

  return (
    <Dialog
      label="Autorisation demandée"
      onClose={() => onDecision(false)}
      closeOnBackdrop={false}
      className="approval"
    >
      <p className={cn("approval__kind", `risk-${request.risk}`)}>
        {riskLabel(request.risk)}, outil {request.name}
      </p>
      <h2>{request.summary}</h2>
      <Details request={request} />
      {sensitive && (
        <p className="approval__warning">
          Cette action peut modifier ou supprimer des fichiers. Vérifie la cible avant d'accepter.
        </p>
      )}
      <div className="dialog__actions">
        <span className="dialog__hint">L'agent attend ta réponse. Échap refuse.</span>
        <button
          type="button"
          className="button"
          onClick={() => onDecision(false)}
          // Always Refuse: an Enter meant for the composer must not approve.
          data-autofocus
        >
          Refuser
        </button>
        <button
          type="button"
          className={cn("button", sensitive ? "button--danger" : "button--primary")}
          onClick={() => onDecision(true)}
        >
          Autoriser
        </button>
      </div>
    </Dialog>
  );
}
