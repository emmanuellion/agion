import { Trash2 } from "lucide-react";
import type { ChatWidth, Palette, Starter, Theme } from "../../lib/types";
import { told } from "../../lib/i18n";
import { COLORS, PALETTES } from "../../lib/look";
import { Section, Segmented, type TabProps } from "./fields";

const THEMES: Array<{ id: Theme; label: string }> = [
  { id: "system", label: "Comme le système" },
  { id: "light", label: "Clair" },
  { id: "dark", label: "Sombre" },
];

const WIDTHS: Array<{ id: ChatWidth; label: string }> = [
  { id: "narrow", label: "Étroite" },
  { id: "medium", label: "Moyenne" },
  { id: "large", label: "Large" },
];

export function AppearanceTab({ draft, update }: TabProps) {
  return (
    <>
      <Section title="Couleurs et affichage">
        <div className="field">
          <span className="field__label">Thème</span>
          <Segmented
            label="Thème"
            value={draft.ui.theme}
            options={THEMES}
            onChange={(theme) => update((config) => ({ ...config, ui: { ...config.ui, theme } }))}
          />
        </div>
        <div className="field">
          <span className="field__label">Ambiance</span>
          <div className="shades" role="radiogroup" aria-label="Ambiance">
            {PALETTES.map(({ id, label }) => (
              <label key={id} className="shade">
                <input
                  type="radio"
                  name="palette"
                  checked={draft.ui.palette === id}
                  onChange={() =>
                    update((config) => ({ ...config, ui: { ...config.ui, palette: id } }))
                  }
                />
                {/* Drawn with the shades it stands for, in the current theme. */}
                <span className="shade__sample" data-palette={id} aria-hidden>
                  <span />
                  <span>
                    <span />
                    <span />
                    <span />
                  </span>
                </span>
                {label}
              </label>
            ))}
          </div>
        </div>
        <AccentField
          accent={draft.ui.accent}
          palette={draft.ui.palette}
          onChange={(accent) => update((config) => ({ ...config, ui: { ...config.ui, accent } }))}
        />
        <div className="field">
          <span className="field__label">Largeur de la conversation</span>
          <Segmented
            label="Largeur de la conversation"
            value={draft.ui.chat_width}
            options={WIDTHS}
            onChange={(chat_width) =>
              update((config) => ({
                ...config,
                ui: { ...config.ui, chat_width },
              }))
            }
          />
          <span className="hint">Elle ne dépasse jamais la fenêtre.</span>
        </div>
      </Section>

      <Section
        title="Suggestions d'accueil"
        description="Les demandes proposées sous la zone de saisie d'une conversation vide. Six au plus ; une suggestion sans bouton ou sans demande n'est pas gardée."
      >
        <StartersEditor
          starters={draft.ui.starters}
          onChange={(starters) =>
            update((config) => ({ ...config, ui: { ...config.ui, starters } }))
          }
        />
      </Section>
    </>
  );
}

/** Colour of the buttons and of the selection: the one of the palette, one of the list, or any other. */
function AccentField({
  accent,
  palette,
  onChange,
}: {
  accent: string;
  palette: Palette;
  onChange: (accent: string) => void;
}) {
  const own = accent !== "" && !COLORS.some(([, value]) => value === accent);
  return (
    <div className="field">
      <span className="field__label">Couleur principale</span>
      <div className="swatches swatches--field" role="radiogroup" aria-label="Couleur principale">
        {[["Celle de l'ambiance", ""] as const, ...COLORS].map(([name, value]) => (
          <button
            type="button"
            role="radio"
            aria-checked={accent === value}
            key={name}
            className={value ? "swatch" : "swatch swatch--default"}
            style={value ? { background: value } : undefined}
            data-palette={value ? undefined : palette}
            title={name}
            aria-label={name}
            onClick={() => onChange(value)}
          />
        ))}
        <input
          type="color"
          className="swatch"
          title="Autre couleur"
          aria-label="Autre couleur"
          aria-checked={own}
          value={accent || "#c6613f"}
          onChange={(event) => onChange(event.target.value)}
        />
      </div>
      <span className="hint">
        Pour les boutons et la sélection. Elle est foncée ou éclaircie si elle manque de contraste.
      </span>
    </div>
  );
}

const MAX_STARTERS = 6;

/** One row per suggestion: the text of its button, then what it writes in the composer. */
function StartersEditor({
  starters,
  onChange,
}: {
  starters: Starter[];
  onChange: (next: Starter[]) => void;
}) {
  const patch = (index: number, change: Partial<Starter>) =>
    onChange(starters.map((item, at) => (at === index ? { ...item, ...change } : item)));
  return (
    <>
      {starters.length > 0 && (
        <ul className="starter-list">
          {starters.map((starter, index) => (
            <li key={index} className="starter-edit">
              <input
                value={told(starter.label)}
                maxLength={40}
                placeholder="Texte du bouton"
                aria-label={`Bouton de la suggestion ${index + 1}`}
                onChange={(event) => patch(index, { label: event.target.value })}
              />
              <input
                value={told(starter.text)}
                maxLength={2000}
                placeholder="Demande écrite dans la zone de saisie"
                aria-label={`Demande de la suggestion ${index + 1}`}
                onChange={(event) => patch(index, { text: event.target.value })}
              />
              <button
                type="button"
                className="icon-button"
                title="Supprimer"
                aria-label={`Supprimer la suggestion ${index + 1}`}
                onClick={() => onChange(starters.filter((_, at) => at !== index))}
              >
                <Trash2 size={15} aria-hidden />
              </button>
            </li>
          ))}
        </ul>
      )}
      <button
        type="button"
        className="button"
        disabled={starters.length >= MAX_STARTERS}
        onClick={() => onChange([...starters, { label: "", text: "" }])}
      >
        Ajouter une suggestion
      </button>
    </>
  );
}
