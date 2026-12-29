import { told } from "../../lib/i18n";
import type { Starter } from "../../lib/types";

function greeting(hour = new Date().getHours()): string {
  return hour >= 5 && hour < 18 ? "Bonjour" : "Bonsoir";
}

/** Shown above the composer while the conversation is empty. The folder sits in the top bar. */
export function EmptyState({ chat = false }: { chat?: boolean }) {
  return (
    <div className="empty">
      <h2>
        {greeting()}, {chat ? "de quoi on parle ?" : "par quoi on commence ?"}
      </h2>
    </div>
  );
}

/** Ready-made requests, under the composer of an empty conversation. They come from the settings. */
export function Starters({
  starters,
  onPick,
}: {
  starters: Starter[];
  onPick: (text: string) => void;
}) {
  if (starters.length === 0) return null;
  return (
    <div className="starters">
      <ul>
        {starters.map((starter, index) => (
          <li key={`${index}-${starter.label}`}>
            <button
              type="button"
              onClick={() => onPick(told(starter.text))}
              title={told(starter.text)}
            >
              {told(starter.label)}
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
