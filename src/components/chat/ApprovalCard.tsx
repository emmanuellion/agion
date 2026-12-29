import { useEffect, useRef, useState } from "react";
import type { AllowRule, ApprovalRequest } from "../../lib/types";
import { cn, prettyJson, riskLabel } from "../../lib/format";
import { told } from "../../lib/i18n";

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
  if (args.overwrite === false)
    return "Crée un nouveau fichier, sans toucher à un fichier existant.";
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

/** A question of the agent (ask_user): one click answers, or a few words of one's own. */
function QuestionCard({
  request,
  onDecision,
}: {
  request: ApprovalRequest;
  onDecision: (decision: boolean | string) => void;
}) {
  const [answer, setAnswer] = useState("");
  const card = useRef<HTMLElement>(null);
  // The card, neither a choice nor the field: what was being typed in the
  // composer must not answer.
  useEffect(() => card.current?.focus(), [request.call_id]);
  const written = answer.trim();

  return (
    <section
      ref={card}
      tabIndex={-1}
      className="approval"
      role="dialog"
      aria-modal="false"
      aria-labelledby="question-title"
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.stopPropagation();
          onDecision(false);
        }
      }}
    >
      <form
        className="approval__box"
        onSubmit={(event) => {
          event.preventDefault();
          if (written) onDecision(written);
        }}
      >
        <h2 id="question-title">{String(argsOf(request).content ?? "")}</h2>
        <div className="question__choices">
          {request.choices?.map((choice) => (
            <button
              key={choice.value}
              type="button"
              className="button"
              onClick={() => onDecision(choice.value)}
            >
              {told(choice.label)}
            </button>
          ))}
        </div>
        <input
          value={answer}
          onChange={(event) => setAnswer(event.target.value)}
          placeholder="Ou écris ta réponse"
          aria-label="Ta réponse"
        />
        <div className="approval__actions">
          <span className="approval__hint">
            L'agent attend ta réponse. Échap passe la question.
          </span>
          <button type="button" className="button" onClick={() => onDecision(false)}>
            Passer
          </button>
          <button type="submit" className="button button--primary" disabled={!written}>
            Répondre
          </button>
        </div>
      </form>
    </section>
  );
}

/** The card of what the agent waits for: a question, or a call to approve. */
export function ApprovalCard(props: {
  request: ApprovalRequest;
  /** Allow or refuse, or the answer clicked or written. */
  onDecision: (decision: boolean | string) => void;
  /** Allows this call and those the rule covers. */
  onAlways: (rule: AllowRule) => void;
}) {
  // A new question starts with an empty field.
  if (props.request.name === "ask_user")
    return <QuestionCard key={props.request.call_id} {...props} />;
  return <CallCard {...props} />;
}

/**
 * The pending call, docked above the composer so the conversation stays readable while
 * deciding. Focus lands on Refuser; Escape inside the card refuses.
 */
function CallCard({
  request,
  onDecision,
  onAlways,
}: {
  request: ApprovalRequest;
  onDecision: (decision: boolean | string) => void;
  onAlways: (rule: AllowRule) => void;
}) {
  const always = request.always;
  // Red for what does not come back, and only for that: a colour seen on every call says nothing.
  const sensitive = request.risk === "destructive";
  const refuse = useRef<HTMLButtonElement>(null);
  // Always Refuse: an Enter meant for the composer must not approve. Each new call takes it back.
  useEffect(() => refuse.current?.focus(), [request.call_id]);

  return (
    <section
      className={cn("approval", sensitive && "is-sensitive")}
      role="alertdialog"
      aria-modal="false"
      aria-labelledby="approval-title"
      aria-describedby={request.reason ? "approval-reason" : undefined}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.stopPropagation();
          onDecision(false);
        }
      }}
    >
      <div className="approval__box">
        <p className={cn("approval__kind", `risk-${request.risk}`)}>
          {riskLabel(request.risk)}, tool {request.name}
        </p>
        <h2 id="approval-title">{told(request.summary)}</h2>
        <Details request={request} />
        {request.reason && (
          <p id="approval-reason" className={sensitive ? "approval__warning" : "approval__note"}>
            {told(request.reason)}
          </p>
        )}
        {always && (
          <p className="approval__note" id="approval-always">
            « Toujours autoriser » ne demandera plus pour {told(always.label)}
            {always.folder && <>, dans {told(always.folder)}</>}.
          </p>
        )}
        <div className="approval__actions">
          <span className="approval__hint">L'agent attend ta réponse. Échap refuse.</span>
          <button type="button" className="button" onClick={() => onDecision(false)} ref={refuse}>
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
                {told(choice.label)}
              </button>
            ))
          ) : (
            <>
              {always && (
                <button
                  type="button"
                  className="button"
                  aria-describedby="approval-always"
                  onClick={() => onAlways(always)}
                >
                  Toujours autoriser
                </button>
              )}
              <button
                type="button"
                className={cn("button", sensitive ? "button--danger" : "button--primary")}
                onClick={() => onDecision(true)}
              >
                Autoriser
              </button>
            </>
          )}
        </div>
      </div>
    </section>
  );
}
