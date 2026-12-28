import { useEffect, useState } from "react";
import { X } from "lucide-react";
import type { ApiCredit, ApiProfile, Usage, UsageSummary, UsageWindow } from "../../lib/types";
import { api } from "../../lib/api";
import { formatNumber } from "../../lib/format";
import { isLocalUrl, programOf } from "../../lib/models";
import { formatMoney, remaining, sessionCostFigure, sessionTokens } from "../../lib/usage";
import { useSessionCost } from "../../hooks/useSessionCost";

/** The windows in the order they fill, with their name here. */
const WINDOWS: Array<[string, string]> = [
  ["five_hour", "Fenêtre de 5 heures"],
  ["seven_day", "Semaine, tous les models"],
  ["seven_day_opus", "Semaine, Opus"],
  ["seven_day_sonnet", "Semaine, Sonnet"],
  ["month", "Mois, tous les models"],
  ["requests", "Requêtes"],
  ["tokens", "Tokens"],
  ["input-tokens", "Tokens en entrée"],
  ["output-tokens", "Tokens en sortie"],
];
const place = (name: string) => {
  const index = WINDOWS.findIndex(([known]) => known === name);
  return index < 0 ? WINDOWS.length : index;
};

/** « 18:50 », with the day when it is another one. */
function moment(at: number, now: number): string {
  const date = new Date(at);
  const today = date.toDateString() === new Date(now).toDateString();
  return date.toLocaleString("fr-FR", {
    ...(today ? {} : { weekday: "long", day: "numeric", month: "long" }),
    hour: "2-digit",
    minute: "2-digit",
  });
}

/** « 2 h 10 », « 3 j 4 h » : how long until a window starts again. */
export function until(ms: number): string {
  const minutes = Math.max(1, Math.ceil(ms / 60_000));
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return minutes % 60 ? `${hours} h ${minutes % 60}` : `${hours} h`;
  return hours % 24 ? `${Math.floor(hours / 24)} j ${hours % 24} h` : `${hours / 24} j`;
}

interface Props {
  sessionId: string;
  usage: Usage | undefined;
  turns: number;
  context: { tokens: number; budget: number } | null;
  /** Connection of the conversation; none with the model of this computer. */
  profile: ApiProfile | undefined;
  /** Changes when the figures may have. */
  revision: string;
  onClose: () => void;
}

/** What `/usage` shows in the conversation: what it consumed, then what the account has left. */
export function UsageCard({ sessionId, usage, turns, context, profile, revision, onClose }: Props) {
  const cost = useSessionCost(sessionId, revision);
  const { input, cached, output } = sessionTokens(cost, usage);
  const sent = input + cached;
  const spent = sessionCostFigure(cost);
  const share = sent > 0 ? Math.round((cached / sent) * 100) : 0;

  return (
    <section className="usage-card" aria-label="Usage">
      <header>
        <h3>Cette conversation</h3>
        <button
          type="button"
          className="icon-button"
          onClick={onClose}
          aria-label="Masquer l'usage"
        >
          <X size={14} aria-hidden />
        </button>
      </header>
      <dl className="facts">
        <div>
          <dt>Messages envoyés</dt>
          <dd>{formatNumber(turns)}</dd>
        </div>
        <div>
          <dt>Tokens en entrée</dt>
          <dd>
            {formatNumber(sent)}
            {cached > 0 && `, dont ${share} % en cache`}
          </dd>
        </div>
        <div>
          <dt>Tokens en sortie</dt>
          <dd>{formatNumber(output)}</dd>
        </div>
        {context && context.budget > 0 && (
          <div>
            <dt>Context</dt>
            <dd>
              {formatNumber(context.tokens)} sur {formatNumber(context.budget)} (
              {Math.round((context.tokens / context.budget) * 100)} %)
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
      <Account profile={profile} revision={revision} />
    </section>
  );
}

function Account({ profile, revision }: { profile: ApiProfile | undefined; revision: string }) {
  const [known, setKnown] = useState<{ id: string; summary: UsageSummary } | null>(null);
  const [credit, setCredit] = useState<{ id: string; told: ApiCredit | null } | null>(null);
  const [now, setNow] = useState(Date.now);
  const { id, base_url: url = "", api_key: key = "" } = profile ?? {};
  const local = !profile || isLocalUrl(url);
  const agent = programOf(url);

  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 30_000);
    return () => window.clearInterval(timer);
  }, []);
  useEffect(() => {
    if (!id || local) return;
    let current = true;
    setNow(Date.now());
    api
      .getApiUsage(id)
      .then((summary) => current && setKnown({ id, summary }))
      .catch(() => undefined);
    // A service that does not answer leaves the estimate from the statement, if there is one.
    (agent ? Promise.resolve(null) : api.fetchApiCredit(url, key).catch(() => null)).then(
      (told) => current && setCredit({ id, told }),
    );
    return () => {
      current = false;
    };
  }, [id, url, key, local, agent, revision]);

  if (local) {
    return (
      <>
        <h3>Quota</h3>
        <p className="hint">Ce model tourne sur ton ordinateur : ni quota, ni crédit.</p>
      </>
    );
  }
  const summary = known?.id === id ? known?.summary : undefined;
  const asked = credit?.id === id ? credit : null;
  const windows = Object.entries(summary?.windows ?? {}).sort(
    ([a], [b]) => place(a) - place(b) || a.localeCompare(b),
  );
  const left = summary && asked ? remaining(summary, asked.told) : null;
  const paid = asked?.told?.spent;
  const nothing = windows.length === 0 && left?.kind === "unknown" && paid == null;
  const last = Math.max(0, ...windows.map(([, window]) => window.at));

  return (
    <>
      <h3>{profile.name}</h3>
      {windows.map(([name, window]) => (
        <Gauge key={name} name={name} window={window} now={now} />
      ))}
      {left && (left.kind !== "unknown" || paid != null) && (
        <dl className="facts">
          {left.kind !== "unknown" && (
            <div>
              <dt>{left.kind === "estimate" ? "Crédit restant, estimé" : "Crédit restant"}</dt>
              <dd>{formatMoney(left.amount, left.currency)}</dd>
            </div>
          )}
          {paid != null && (
            <div>
              <dt>Dépensé avec cette clé</dt>
              <dd>{formatMoney(paid, asked?.told?.currency ?? "USD")}</dd>
            </div>
          )}
        </dl>
      )}
      {!left && windows.length === 0 && <p className="hint">Lecture en cours…</p>}
      {nothing && (
        <p className="hint">
          {agent === "claude-code" || agent === "codex"
            ? "Le quota s'affichera après la prochaine réponse de ce compte dans Agion."
            : "Ce service n'a communiqué ni quota, ni crédit."}
        </p>
      )}
      {last > 0 && (
        <p className="hint">
          Relevé à la dernière réponse reçue dans Agion ({moment(last, now)}). Ce que tu utilises
          ailleurs depuis n'y est pas.
        </p>
      )}
    </>
  );
}

function Gauge({ name, window, now }: { name: string; window: UsageWindow; now: number }) {
  const label = WINDOWS.find(([known]) => known === name)?.[1] ?? name.replace(/[-_]/g, " ");
  const resets = window.resets_at === null ? null : window.resets_at * 1000;
  // Started again since: what was used then no longer counts.
  const over = resets !== null && resets <= now;
  const percent = window.used === null ? null : Math.round(window.used * 100);
  return (
    <div className="gauge">
      <div className="gauge__line">
        <span>{label}</span>
        {!over && (
          <strong>
            {percent !== null
              ? `${percent} % utilisé`
              : window.left !== null && `${formatNumber(window.left)} restants`}
          </strong>
        )}
      </div>
      {!over && percent !== null && (
        <div
          className="gauge__bar"
          role="meter"
          aria-label={label}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={percent}
          data-high={percent >= 80 || undefined}
        >
          <span style={{ width: `${Math.min(100, percent)}%` }} />
        </div>
      )}
      {resets !== null && (
        <span className="hint">
          {over
            ? `Remis à zéro ${preposition(resets, now)}${moment(resets, now)}`
            : `Remise à zéro ${preposition(resets, now)}${moment(resets, now)}, dans ${until(resets - now)}`}
        </span>
      )}
    </div>
  );
}

/** « à 18:50 », but « lundi 29 décembre à 18:50 ». */
const preposition = (at: number, now: number) =>
  new Date(at).toDateString() === new Date(now).toDateString() ? "à " : "";
