import { useState } from "react";
import { ChevronRight, MessagesSquare } from "lucide-react";
import type { Crossing, Peer } from "../../lib/exchange";
import { cn, plural } from "../../lib/format";

type NameOf = (peer: Peer) => string;

/**
 * What passed between this conversation and others: lines as quiet as those of
 * the actions, told apart by their dotted edge, their icon and the name in bold.
 */
export function Exchange({
  crossings,
  titleOf,
  onOpen,
  onOpenPath,
}: {
  crossings: Crossing[];
  /** The current title of a conversation, when it still exists. */
  titleOf?: (id: string) => string | undefined;
  onOpen?: (id: string) => void;
  onOpenPath: (path: string) => void;
}) {
  const nameOf: NameOf = ({ id, title }) =>
    titleOf?.(id) ||
    title ||
    crossings.flatMap(({ peers }) => peers).find((peer) => peer.id === id && peer.title)?.title ||
    "une autre conversation";

  return (
    <section className="tools exchange" aria-label="Échange entre conversations">
      {crossings.map((crossing) => (
        <CrossingRow
          key={crossing.key}
          crossing={crossing}
          nameOf={nameOf}
          onOpen={onOpen}
          canOpen={(id) => Boolean(onOpen) && titleOf?.(id) !== undefined}
          onOpenPath={onOpenPath}
        />
      ))}
    </section>
  );
}

function CrossingRow({
  crossing,
  nameOf,
  onOpen,
  canOpen,
  onOpenPath,
}: {
  crossing: Crossing;
  nameOf: NameOf;
  onOpen?: (id: string) => void;
  canOpen: (id: string) => boolean;
  onOpenPath: (path: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const { peers, text, state } = crossing;
  const alone = peers.length === 1 ? peers[0] : null;
  const shared = new Set(peers.flatMap((peer) => peer.shared)).size;
  const hasMore = Boolean(text) || !alone || alone.shared.length > 0 || canOpen(alone.id);
  const notes = [
    state === "answered" && "réponse reçue",
    state === "silent" && "sans réponse",
    alone?.running !== undefined && (alone.running ? "au travail" : "à l'arrêt"),
    shared > 0 && plural(shared, "fichier en commun|fichiers en commun"),
  ].filter(Boolean);

  return (
    <div className={cn("tool", state === "waiting" && "is-waiting")}>
      <button
        type="button"
        className="tool__head"
        onClick={() => setOpen(!open)}
        aria-expanded={hasMore ? open : undefined}
        disabled={!hasMore}
      >
        <MessagesSquare size={14} className="tool__icon" aria-hidden />
        <span className="tool__summary">
          <Caption crossing={crossing} name={alone && nameOf(alone)} />
        </span>
        {notes.length > 0 && <span className="tool__count">{notes.join(" · ")}</span>}
        {hasMore && (
          <ChevronRight size={14} className={cn("tool__chevron", open && "is-open")} aria-hidden />
        )}
      </button>
      {open && hasMore && (
        <div className="tool__body">
          {text && <p className="exchange__words">{text}</p>}
          {peers.map((peer) => (
            <div key={peer.id} className="exchange__peer">
              {!alone && <strong>{nameOf(peer)}</strong>}
              {!alone && peer.running !== undefined && (
                <span>{peer.running ? "au travail" : "à l'arrêt"}</span>
              )}
              {peer.shared.map((path) => (
                <button
                  key={path}
                  type="button"
                  className="link"
                  onClick={() => onOpenPath(path)}
                  title={path}
                >
                  {path.split(/[\\/]/).pop()}
                </button>
              ))}
              {canOpen(peer.id) && (
                <button
                  type="button"
                  className="link"
                  onClick={() => onOpen?.(peer.id)}
                  title={`Ouvrir « ${nameOf(peer)} »`}
                >
                  Ouvrir la conversation
                </button>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/** `name` is missing when several conversations were looked at. */
function Caption({ crossing, name }: { crossing: Crossing; name: string | null }) {
  const { kind, state, peers } = crossing;
  const who = (
    <strong>{name ?? plural(peers.length, "autre conversation|autres conversations")}</strong>
  );
  if (kind === "heard") return <>Message de {who}</>;
  if (kind === "met") return <>Mêmes fichiers que {who}</>;
  if (kind === "looked") return name ? <>Regarde où en est {who}</> : <>Regarde où en sont {who}</>;
  if (state === "waiting") return <>Attend la réponse de {who}</>;
  return <>Message à {who}</>;
}
