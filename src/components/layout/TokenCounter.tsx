import { useCallback, useMemo, useRef, useState } from "react";
import { ArrowDown, ArrowUp } from "lucide-react";
import type { Message, Usage } from "../../lib/types";
import { costliestAgents, costliestTools } from "../../lib/breakdown";
import { formatNumber } from "../../lib/format";
import { formatTokens, sessionCostFigure, sessionTokens } from "../../lib/usage";
import { useDismiss } from "../../hooks/useDismiss";
import { useSessionCost } from "../../hooks/useSessionCost";

interface Props {
  sessionId: string | null;
  usage: Usage | undefined;
  /** Changes with each message, to read the count again during a run. */
  revision: unknown;
  messages: Message[];
  context: { tokens: number; budget: number } | null;
}

/** Tokens of the conversation in the top bar, with the detail on a click. */
export function TokenCounter({ sessionId, usage, revision, messages, context }: Props) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(root, open, close);
  const cost = useSessionCost(sessionId, revision);

  const { requests, input, cached, output } = sessionTokens(cost, usage);
  const sent = input + cached;
  if (sent + output === 0) return null;
  const share = sent > 0 ? Math.round((cached / sent) * 100) : 0;
  const spent = sessionCostFigure(cost);
  const models = cost?.models ?? [];

  return (
    <div className="menu tokens" ref={root}>
      <button
        type="button"
        className="menu__trigger"
        onClick={() => setOpen(!open)}
        aria-haspopup="dialog"
        aria-expanded={open}
        title="Tokens de la conversation : envoyés, écrits, lus en cache"
        aria-label={`Tokens de la conversation : ${formatTokens(sent)} envoyés, ${formatTokens(output)} écrits, ${share} % lus en cache`}
      >
        <ArrowUp size={12} aria-hidden />
        {formatTokens(sent)}
        <ArrowDown size={12} aria-hidden />
        {formatTokens(output)}
        <span className="tokens__cache">{share} % en cache</span>
      </button>
      {open && (
        <div className="menu__popover" role="dialog" aria-label="Tokens de la conversation">
          <dl className="facts">
            <div>
              <dt>Entrée, envoyés au model</dt>
              <dd>{formatNumber(sent)}</dd>
            </div>
            <div>
              <dt>dont lus en cache</dt>
              <dd>
                {formatNumber(cached)} ({share} %)
              </dd>
            </div>
            <div>
              <dt>Sortie, écrits par le model</dt>
              <dd>{formatNumber(output)}</dd>
            </div>
            {requests > 0 && (
              <div>
                <dt>Appels</dt>
                <dd>{formatNumber(requests)}</dd>
              </div>
            )}
            {context && (
              <div>
                <dt>Context</dt>
                <dd>
                  {formatNumber(context.tokens)} sur {formatNumber(context.budget)}
                </dd>
              </div>
            )}
            {spent && (
              <div title={spent.title}>
                <dt>Coût</dt>
                <dd>{spent.value}</dd>
              </div>
            )}
          </dl>
          {models.length > 1 && (
            <table className="usage">
              <thead>
                <tr>
                  <th scope="col">Model</th>
                  <th scope="col">Entrée</th>
                  <th scope="col">Cache</th>
                  <th scope="col">Sortie</th>
                </tr>
              </thead>
              <tbody>
                {models.map((model) => (
                  <tr key={model.model}>
                    <th scope="row" title={model.model}>
                      {model.model}
                    </th>
                    <td>{formatTokens(model.input + model.cached)}</td>
                    <td>{formatTokens(model.cached)}</td>
                    <td>{formatTokens(model.output)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          <Breakdown messages={messages} />
        </div>
      )}
    </div>
  );
}

/** What the sub-agents and the tools took. Only there while the detail is open. */
function Breakdown({ messages }: { messages: Message[] }) {
  const agents = useMemo(() => costliestAgents(messages), [messages]);
  const tools = useMemo(() => costliestTools(messages), [messages]);
  const total = (kind: "prompt_tokens" | "cached_tokens" | "completion_tokens") =>
    formatTokens(agents.reduce((sum, agent) => sum + (agent.usage?.[kind] ?? 0), 0));

  return (
    <>
      {agents.length > 0 && (
        <table className="usage">
          <caption>Subagents, du plus au moins coûteux</caption>
          <thead>
            <tr>
              <th scope="col">Mission</th>
              <th scope="col">Entrée</th>
              <th scope="col">Cache</th>
              <th scope="col">Sortie</th>
            </tr>
          </thead>
          <tbody>
            {agents.map(({ id, task, model, usage, tokens }) => (
              <tr key={id}>
                <th scope="row" title={task}>
                  {task}
                  {model && <small>{model}</small>}
                </th>
                {usage ? (
                  <>
                    <td>{formatTokens(usage.prompt_tokens)}</td>
                    <td>{formatTokens(usage.cached_tokens)}</td>
                    <td>{formatTokens(usage.completion_tokens)}</td>
                  </>
                ) : (
                  <td colSpan={3}>{tokens ? `${formatTokens(tokens)} au total` : "non compté"}</td>
                )}
              </tr>
            ))}
          </tbody>
          {agents.length > 1 && (
            <tfoot>
              <tr>
                <th scope="row">{agents.length} subagents</th>
                <td>{total("prompt_tokens")}</td>
                <td>{total("cached_tokens")}</td>
                <td>{total("completion_tokens")}</td>
              </tr>
            </tfoot>
          )}
        </table>
      )}
      {tools.length > 0 && (
        <table className="usage">
          <caption>
            Tools, estimation
            <small>
              D'après la longueur des textes. Chaque résultat est ensuite relu, surtout en cache,
              aux appels suivants.
            </small>
          </caption>
          <thead>
            <tr>
              <th scope="col">Tool</th>
              <th scope="col">Appels</th>
              <th scope="col">Demande</th>
              <th scope="col">Résultat</th>
            </tr>
          </thead>
          <tbody>
            {tools.map(({ name, calls, written, read }) => (
              <tr key={name}>
                <th scope="row" title={name}>
                  {name}
                </th>
                <td>{formatNumber(calls)}</td>
                <td>{formatTokens(written)}</td>
                <td>{formatTokens(read)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </>
  );
}
