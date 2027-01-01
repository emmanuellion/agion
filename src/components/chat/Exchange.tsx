import { useState } from "react";
import type { Crossing, Peer } from "../../lib/exchange";
import { cn, plural } from "../../lib/format";

/** Past this, a message shows its start and waits behind a button. */
const LONG = 260;
const SHOWN_FILES = 3;

function caption({ kind, state, peers }: Crossing): string {
  if (kind === "heard") return "Message reçu";
  if (kind === "looked")
    return peers.length > 1 ? "Vérifie où elles en sont" : "Vérifie où elle en est";
  if (kind === "met") return "Mêmes fichiers modifiés";
  if (state === "waiting") return "Attend sa réponse";
  if (state === "answered") return "Message envoyé, réponse reçue";
  if (state === "silent") return "Message envoyé, resté sans réponse";
  return "Message envoyé";
}

/**
 * What passed between this conversation and others, drawn as a line between two
 * sides: full for a message, dashed for a look, and pointing to who it reaches.
 */
export function Exchange({
  crossings,
  fresh,
  titleOf,
  onOpen,
  onOpenPath,
}: {
  crossings: Crossing[];
  /** Happening now: a new line draws itself. */
  fresh: boolean;
  /** The current title of a conversation, when it still exists. */
  titleOf?: (id: string) => string | undefined;
  onOpen?: (id: string) => void;
  onOpenPath: (path: string) => void;
}) {
  const { peers } = crossings[0];
  const nameOf = (peer: Peer) =>
    titleOf?.(peer.id) ||
    peer.title ||
    crossings.flatMap((crossing) => crossing.peers).find(({ title }) => title)?.title ||
    "Une autre conversation";
  const name = (peer: Peer) =>
    onOpen && titleOf?.(peer.id) !== undefined ? (
      <button
        type="button"
        className="exchange__name"
        onClick={() => onOpen(peer.id)}
        title={`Ouvrir « ${nameOf(peer)} »`}
      >
        {nameOf(peer)}
      </button>
    ) : (
      <span className="exchange__name">{nameOf(peer)}</span>
    );

  return (
    <section
      className={cn("exchange", fresh && "is-fresh")}
      aria-label="Échange entre conversations"
    >
      <header className="exchange__sides">
        <span className="exchange__name">Cette conversation</span>
        {peers.length === 1 ? (
          name(peers[0])
        ) : (
          <span className="exchange__name">
            {plural(peers.length, "autre conversation|autres conversations")}
          </span>
        )}
      </header>
      <ol className="exchange__lines">
        {crossings.map((crossing) => (
          <li key={crossing.key} className={`crossing crossing--${crossing.kind}`}>
            <div className="crossing__way">
              <span className="crossing__caption">{caption(crossing)}</span>
              <span className="crossing__line" aria-hidden>
                {crossing.state === "waiting" && <span className="crossing__dot" />}
              </span>
            </div>
            {crossing.text && <Words text={crossing.text} />}
            {crossing.peers.map((peer) => (
              <div key={peer.id} className="crossing__peer">
                {crossing.peers.length > 1 && name(peer)}
                {peer.running !== undefined && (
                  <span>{peer.running ? "Au travail" : "À l'arrêt"}</span>
                )}
                <Files paths={peer.shared} onOpenPath={onOpenPath} />
              </div>
            ))}
          </li>
        ))}
      </ol>
    </section>
  );
}

function Words({ text }: { text: string }) {
  const [open, setOpen] = useState(false);
  const long = text.length > LONG || text.split("\n").length > 4;
  return (
    <div className="crossing__words">
      <p className={cn(long && !open && "is-cut")}>{text}</p>
      {long && (
        <button type="button" className="link" onClick={() => setOpen(!open)} aria-expanded={open}>
          {open ? "Réduire" : "Tout lire"}
        </button>
      )}
    </div>
  );
}

/** The files both conversations changed: where they may get in each other's way. */
function Files({ paths, onOpenPath }: { paths: string[]; onOpenPath: (path: string) => void }) {
  if (paths.length === 0) return null;
  const more = paths.length - SHOWN_FILES;
  return (
    <span className="crossing__files">
      <span>{plural(paths.length, "fichier en commun|fichiers en commun")}</span>
      {paths.slice(0, SHOWN_FILES).map((path) => (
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
      {more > 0 && <span>et {more} de plus</span>}
    </span>
  );
}
