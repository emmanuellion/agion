import { useEffect } from "react";
import { AlertTriangle, Check, ShieldAlert, X } from "lucide-react";
import type { ApprovalRequest } from "../types";
import { cn, prettyJson, riskLabel, riskTone } from "../helpers";

interface Props {
  request: ApprovalRequest;
  onDecision: (allow: boolean) => void;
}

export function ApprovalModal({ request, onDecision }: Props) {
  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if (event.key === "Escape") onDecision(false);
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [onDecision]);

  const dangerous = request.risk === "destructive" || request.risk === "shell";
  const args = (request.args && typeof request.args === "object"
    ? request.args
    : {}) as Record<string, unknown>;
  const oldString = typeof args.old_string === "string" ? args.old_string : null;
  const newString = typeof args.new_string === "string" ? args.new_string : null;
  const isEdit = request.name === "edit_file" && oldString !== null && newString !== null;
  const patch = request.name === "apply_patch" ? String(args.patch ?? "") : null;

  return (
    <div className="overlay overlay--top" role="dialog" aria-modal="true">
      <div className={cn("approval", dangerous && "approval--danger")}>
        <div className="approval__icon">
          {dangerous ? <ShieldAlert size={24} /> : <AlertTriangle size={24} />}
        </div>
        <div className="approval__body">
          <div className="approval__eyebrow">
            Autorisation requise
            <span className={cn("badge", `badge--${riskTone(request.risk)}`)}>
              {riskLabel(request.risk)}
            </span>
          </div>
          <h2>{request.summary}</h2>
          <p className="approval__reason">{request.reason}</p>

          <div className="approval__tool">
            <span className="approval__tool-name">{request.name}</span>
            {patch !== null ? (
              <pre className="approval__patch">{patch}</pre>
            ) : isEdit ? (
              <div className="approval__diff" aria-label="Diff de la modification">
                {oldString.split("\n").map((line, index) => (
                  <div className="approval__diff-line is-removed" key={`old-${index}`}>
                    <span>-</span>
                    <code>{line}</code>
                  </div>
                ))}
                {newString.split("\n").map((line, index) => (
                  <div className="approval__diff-line is-added" key={`new-${index}`}>
                    <span>+</span>
                    <code>{line}</code>
                  </div>
                ))}
              </div>
            ) : (
              <pre>{prettyJson(request.args)}</pre>
            )}
          </div>

          {dangerous && (
            <p className="approval__warning">
              Cette action peut modifier ou supprimer des fichiers sur ton ordinateur.
              Vérifie le chemin avant d'autoriser.
            </p>
          )}

          <div className="approval__actions">
            <button type="button" className="button ghost" onClick={() => onDecision(false)}>
              <X size={15} />
              Refuser
            </button>
            <button
              type="button"
              className={cn("button", dangerous ? "danger" : "primary")}
              onClick={() => onDecision(true)}
            >
              <Check size={15} />
              Autoriser
            </button>
          </div>
          <div className="approval__hint">
            L'agent est en pause jusqu'à ta réponse. Échap pour refuser.
          </div>
        </div>
      </div>
    </div>
  );
}
