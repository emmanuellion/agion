import { useCallback, useEffect, useRef, useState } from "react";
import { cn, formatNumber } from "../../lib/format";
import { formatTokens } from "../../lib/usage";
import { useDismiss } from "../../hooks/useDismiss";

interface Props {
  /** How long the service keeps the conversation, in milliseconds. Null: no expiry. */
  life: number | null;
  since: number;
  running: boolean;
  /** Size of the conversation, all of it read from the cache at the next message. */
  tokens: number | null;
  budget: number | null;
}

/** "23 h 04", "42:18": the seconds only matter in the last hour. */
export function countdown(ms: number): string {
  const seconds = Math.ceil(ms / 1000);
  const two = (value: number) => String(value).padStart(2, "0");
  if (seconds > 3600)
    return `${Math.floor(seconds / 3600)} h ${two(Math.floor(seconds / 60) % 60)}`;
  return `${Math.floor(seconds / 60)}:${two(seconds % 60)}`;
}

const RADIUS = 6;
const LENGTH = 2 * Math.PI * RADIUS;

/** What the service keeps of the conversation, and the time left before it forgets. */
export function CacheMeter({ life, since, running, tokens, budget }: Props) {
  const [open, setOpen] = useState(false);
  const [now, setNow] = useState(Date.now);
  const root = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(root, open, close);

  // The clock can be up to a second behind a new message.
  const left = running ? (life ?? 0) : Math.min(life ?? 0, Math.max(0, since + (life ?? 0) - now));
  const ticking = life !== null && since > 0 && !running;
  const expired = left === 0;
  useEffect(() => {
    if (!ticking) return;
    setNow(Date.now());
    if (since + life <= Date.now()) return;
    const timer = window.setInterval(() => {
      setNow(Date.now());
      if (since + life <= Date.now()) window.clearInterval(timer);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [ticking, since, life]);

  if (life === null || since === 0) return null;
  const share = left / life;
  const state = running ? "live" : expired ? "expired" : share < 0.2 ? "soon" : "warm";
  const text = {
    live: "actif",
    expired: "cache expiré",
    soon: countdown(left),
    warm: countdown(left),
  };
  const filled = tokens !== null && budget ? Math.min(1, tokens / budget) : null;
  const kept = tokens === null ? "la conversation" : `${formatNumber(tokens)} tokens`;
  const advice = {
    live: "L'agent travaille : chaque appel remet le minuteur à zéro.",
    expired: `Le provider a sans doute oublié ${kept} : le prochain message les fera relire au prix fort.`,
    soon: "Bientôt expiré : un message envoyé maintenant relit encore tout au prix du cache.",
    warm: "Un message envoyé avant la fin relit tout au prix du cache et relance le minuteur.",
  }[state];

  return (
    <div className={cn("menu tokens cache", `is-${state}`)} ref={root}>
      <button
        type="button"
        className="menu__trigger"
        onClick={() => setOpen(!open)}
        aria-haspopup="dialog"
        aria-expanded={open}
        title={`Cache de la conversation. ${advice}`}
        aria-label={`Cache de la conversation : ${text[state]}`}
      >
        <svg className="cache__ring" viewBox="0 0 16 16" width={14} height={14} aria-hidden>
          <circle cx={8} cy={8} r={RADIUS} />
          <circle
            className="cache__left"
            cx={8}
            cy={8}
            r={RADIUS}
            strokeDasharray={LENGTH}
            strokeDashoffset={LENGTH * (1 - share)}
          />
        </svg>
        <span className="cache__time">{text[state]}</span>
      </button>
      {open && (
        <div className="menu__popover" role="dialog" aria-label="Cache de la conversation">
          <div className="cache__clock">
            <strong>{text[state]}</strong>
            <span>
              {expired ? `après ${lifeText(life)} sans message` : `sur ${lifeText(life)}`}
            </span>
          </div>
          <Bar value={share} />
          <p className="cache__advice">{advice}</p>
          {tokens !== null && (
            <>
              <dl className="facts">
                <div>
                  <dt>{expired ? "À relire au prix fort" : "Gardés en cache"}</dt>
                  <dd>
                    {formatTokens(tokens)}
                    {budget ? ` sur ${formatTokens(budget)}` : ""}
                  </dd>
                </div>
              </dl>
              {filled !== null && <Bar value={filled} />}
            </>
          )}
          <p className="hint">
            Durée annoncée par le provider, ou la plus courante quand il n'en donne pas. Il peut
            oublier plus tôt.
          </p>
        </div>
      )}
    </div>
  );
}

const lifeText = (life: number) =>
  life < 3_600_000 ? `${life / 60_000} min` : `${life / 3_600_000} h`;

const Bar = ({ value }: { value: number }) => (
  <div className="cache__bar" aria-hidden>
    <span style={{ transform: `scaleX(${value})` }} />
  </div>
);
