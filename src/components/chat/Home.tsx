import type { CSSProperties } from "react";
import { ChevronRight } from "lucide-react";
import type { RunMark } from "../../hooks/useAgentRun";
import { api } from "../../lib/api";
import { cn } from "../../lib/format";
import { told } from "../../lib/i18n";
import type { SessionSummary } from "../../lib/types";
import { Thumb } from "./WorkCard";

const RECENT = 6;
const ago = new Intl.RelativeTimeFormat("fr-FR", { numeric: "auto" });

/** « il y a 5 minutes », « hier », « il y a 3 jours ». */
function since(time: number, now = Date.now()): string {
  const minutes = Math.round((time - now) / 60_000);
  if (minutes > -1) return "à l'instant";
  if (minutes > -60) return ago.format(minutes, "minute");
  const midnight = (value: number) => new Date(value).setHours(0, 0, 0, 0);
  const days = Math.round((midnight(time) - midnight(now)) / 86_400_000);
  return days === 0 ? ago.format(Math.round(minutes / 60), "hour") : ago.format(days, "day");
}

/** What a conversation is at, the one that waits for the user first. */
function stateOf(mark: RunMark): { rank: number; text: string; dot: string } {
  if (mark.approval) {
    return {
      rank: 0,
      text: `Attend ta validation : ${told(mark.approval.summary)}`,
      dot: "is-starting",
    };
  }
  if (mark.state === "failed") return { rank: 1, text: "Arrêtée sur une erreur", dot: "is-error" };
  if (mark.state === "done") return { rank: 2, text: "Réponse prête", dot: "is-running" };
  return { rank: 3, text: "En cours", dot: "" };
}

/** Under an empty conversation: what goes on elsewhere, then the latest work to take up again. */
export function Home({
  sessions,
  runs,
  currentId,
  onOpen,
}: {
  sessions: SessionSummary[];
  runs: Record<string, RunMark>;
  currentId: string | null;
  onOpen: (id: string) => void;
}) {
  const others = sessions.filter((item) => item.id !== currentId && item.message_count > 0);
  const active = others
    .flatMap((session) => (runs[session.id] ? [{ session, ...stateOf(runs[session.id]) }] : []))
    .sort((a, b) => a.rank - b.rank);
  const recent = others
    .filter((item) => !runs[item.id])
    .sort((a, b) => b.updated_at - a.updated_at)
    .slice(0, RECENT);

  return (
    <>
      {active.length > 0 && (
        <section className="home__section" aria-label="En ce moment">
          <h3>En ce moment</h3>
          <ul className="home__active">
            {active.map(({ session, text, dot }) => (
              <li key={session.id}>
                <button type="button" onClick={() => onOpen(session.id)}>
                  {dot ? (
                    <span className={cn("dot", dot)} aria-hidden />
                  ) : (
                    <span className="spinner" aria-hidden />
                  )}
                  <span className="home__title">{session.title}</span>
                  <span className="home__state">{text}</span>
                  <ChevronRight size={14} aria-hidden />
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
      {recent.length > 0 && (
        <section className="home__section" aria-label="Reprendre">
          <h3>Reprendre</h3>
          <ul className="home__recent">
            {recent.map((session) => (
              <li key={session.id}>
                <button
                  type="button"
                  className={cn("tile", session.color && "has-color")}
                  style={
                    session.color ? ({ "--session": session.color } as CSSProperties) : undefined
                  }
                  onClick={() => onOpen(session.id)}
                >
                  {session.image && (
                    <Thumb
                      key={session.image}
                      label=""
                      path={session.image}
                      load={() => api.readPreview(session.image!)}
                    />
                  )}
                  <span className="tile__title">{session.title}</span>
                  <span className="tile__text">{session.result || session.preview}</span>
                  <span className="tile__time">{since(session.updated_at)}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  );
}
