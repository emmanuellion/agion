import { shortcut } from "../../lib/format";
import { Dialog } from "../ui/Dialog";

const GROUPS: Array<[string, Array<[string, string]>]> = [
  [
    "Partout",
    [
      [shortcut("K"), "Chercher une action ou une conversation"],
      [shortcut("N"), "Nouvelle conversation"],
      [shortcut("F"), "Chercher dans la conversation"],
      [shortcut("B"), "Afficher ou masquer les conversations"],
      [shortcut("J"), "Ouvrir ou masquer le terminal"],
      [shortcut(","), "Ouvrir les réglages"],
      ["Ctrl+Tab", "Conversation suivante"],
      [`${shortcut("+")}  ${shortcut("−")}  ${shortcut("0")}`, "Agrandir, réduire, taille normale"],
      [shortcut("/"), "Cette liste"],
    ],
  ],
  [
    "Pendant que l'agent travaille",
    [
      ["Échap", "Arrêter l'agent, ou refuser ce qu'il demande"],
      [shortcut("↵"), "Autoriser ce qu'il demande"],
    ],
  ],
  [
    "Dans la zone de texte",
    [
      ["Entrée", "Envoyer"],
      ["Maj+Entrée", "Nouvelle ligne"],
      ["↑", "Reprendre ton dernier message, si la zone est vide"],
      ["/", "Commandes et skills"],
      ["@", "Joindre un fichier du projet"],
    ],
  ],
];

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  return (
    <Dialog label="Raccourcis clavier" onClose={onClose} className="project">
      <h2>Raccourcis clavier</h2>
      {GROUPS.map(([title, shortcuts]) => (
        <section key={title} className="shortcuts">
          <h3>{title}</h3>
          <dl>
            {shortcuts.map(([keys, what]) => (
              <div key={keys}>
                <dt>{what}</dt>
                <dd>
                  <kbd>{keys}</kbd>
                </dd>
              </div>
            ))}
          </dl>
        </section>
      ))}
      <div className="dialog__actions">
        <button type="button" className="button button--primary" onClick={onClose}>
          Fermer
        </button>
      </div>
    </Dialog>
  );
}
