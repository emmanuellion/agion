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

/** One line of a unified patch: its sign, its text and how to colour it. */
function patchLine(line: string) {
  const header = line.startsWith("+++") || line.startsWith("---");
  const sign = header ? "" : line[0];
  if (sign === "+") return { sign, code: line.slice(1), className: "diff__added" };
  if (sign === "-") return { sign, code: line.slice(1), className: "diff__removed" };
  if (sign === " ") return { sign, code: line.slice(1), className: undefined };
  return { sign: "", code: line, className: undefined };
}

function PatchLines({ patch }: { patch: string }) {
  return (
    <div className="diff" aria-label="Patch proposé">
      {patch.split("\n").map((line, index) => {
        const { sign, code, className } = patchLine(line);
        return (
          <div key={index} className={className}>
            <span aria-hidden>{sign || " "}</span>
            <code>{code}</code>
          </div>
        );
      })}
    </div>
  );
}

/** What write_file does to an existing file: its arguments say it, not whether the file exists. */
function writeEffect(args: Record<string, unknown>) {
  if (args.append === true) return "Ajoute ce texte à la fin du fichier.";
  if (args.overwrite === false) return "Crée un nouveau fichier, sans toucher à un fichier existant.";
  return "Remplace tout le contenu du fichier s'il existe déjà.";
}

function argsOf(request: ApprovalRequest) {
  return (request.args && typeof request.args === "object" ? request.args : {}) as Record<
    string,
    unknown
  >;
}

/** What the call will do, in the most readable form its arguments allow. */
function Details({ request }: { request: ApprovalRequest }) {
  const args = argsOf(request);
  const text = (key: string) => (typeof args[key] === "string" ? (args[key] as string) : null);

  const before = text("old_string");
  const after = text("new_string");
  if (request.name === "edit_file" && before !== null && after !== null) {
    return (
      <div className="diff" aria-label="Modification proposée">
        <DiffLines text={before} sign="-" />
        <DiffLines text={after} sign="+" />
      </div>
    );
  }
  const patch = text("patch");
  if (request.name === "apply_patch" && patch !== null) return <PatchLines patch={patch} />;
  const body = patch ?? text("command") ?? text("code") ?? text("content");
  return (
    <>
      {request.name === "write_file" && <p className="approval__note">{writeEffect(args)}</p>}
      <pre className="approval__code">{body ?? prettyJson(request.args)}</pre>
    </>
  );
}

export function ApprovalDialog({
  request,
  onDecision,
}: {
  request: ApprovalRequest;
  /** Allow or refuse, or the value of the server's choice clicked. */
  onDecision: (decision: boolean | string) => void;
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
        {request.choices?.length ? (
          request.choices.map((choice) => (
            <button
              key={choice.value}
              type="button"
              className="button"
              onClick={() => onDecision(choice.value)}
            >
              {choice.label}
            </button>
          ))
        ) : (
          <button
            type="button"
            className={cn("button", sensitive ? "button--danger" : "button--primary")}
            onClick={() => onDecision(true)}
          >
            Autoriser
          </button>
        )}
      </div>
    </Dialog>
  );
}
