import { useEffect, useState, type MouseEvent, type ReactNode } from "react";
import { ChevronRight } from "lucide-react";
import type { Config } from "../../lib/types";
import { cn } from "../../lib/format";
import { FieldName } from "../ui/Select";

/** Props shared by every settings tab: the unsaved copy and how to change it. */
export interface TabProps {
  draft: Config;
  update: (change: (config: Config) => Config) => void;
  /** Shows the technical settings most people never touch. */
  expert: boolean;
}

export function patchAgent(update: TabProps["update"], patch: Partial<Config["agent"]>) {
  update((config) => ({ ...config, agent: { ...config.agent, ...patch } }));
}

export function patchTools(update: TabProps["update"], patch: Partial<Config["tools"]>) {
  update((config) => ({ ...config, tools: { ...config.tools, ...patch } }));
}

export function Section({
  title,
  description,
  children,
}: {
  /** Without one, its settings follow the title of the page. */
  title?: string;
  description?: string;
  children?: ReactNode;
}) {
  return (
    <section className="section">
      {title && <h3>{title}</h3>}
      {description && <p className="section__desc">{description}</p>}
      {children && <div className="section__body">{children}</div>}
    </section>
  );
}

/**
 * One setting: its name and what it does on the left, its control on the right.
 * `wide`, the control goes under them, for a long text.
 */
export function Field({
  label,
  hint,
  wide,
  group,
  children,
}: {
  label: string;
  hint?: ReactNode;
  wide?: boolean;
  /** For several controls that carry their own names. */
  group?: boolean;
  children: ReactNode;
}) {
  const Tag = group ? "div" : "label";
  return (
    <Tag
      className={cn("field", wide ? "field--wide" : "field--row", !hint && "is-bare")}
      onClick={(event: MouseEvent<HTMLElement>) => {
        // Reading the text of a list must not open it. A box to type in still takes the focus.
        const text = (event.target as Element).closest(".field__label, .hint");
        const list = event.currentTarget.querySelector('[role="combobox"]');
        if (text && list) event.preventDefault();
      }}
    >
      <span className="field__label">{label}</span>
      {/* Before the hint, which may hold a link: a label names the first control it meets. */}
      <span className="field__control">
        <FieldName.Provider value={label}>{children}</FieldName.Provider>
      </span>
      {hint && <span className="hint">{hint}</span>}
    </Tag>
  );
}

export function NumberField({
  label,
  hint,
  value,
  onChange,
  min,
  max,
  step,
}: {
  label: string;
  hint?: ReactNode;
  value: number;
  onChange: (value: number) => void;
  min: number;
  max: number;
  step?: number;
}) {
  return (
    <Field label={label} hint={hint}>
      <input
        type="number"
        value={value}
        min={min}
        max={max}
        step={step}
        onChange={(event) => onChange(Number(event.target.value))}
      />
    </Field>
  );
}

/** Textarea bound to a list of strings, one per line. */
export function LinesField({
  label,
  hint,
  value,
  onChange,
  placeholder,
}: {
  label: string;
  hint?: string;
  value: string[];
  onChange: (value: string[]) => void;
  placeholder?: string;
}) {
  return (
    <Field label={label} hint={hint} wide>
      <textarea
        rows={3}
        defaultValue={value.join("\n")}
        placeholder={placeholder}
        onChange={(event) =>
          onChange(
            event.target.value
              .split("\n")
              .map((line) => line.trim())
              .filter(Boolean),
          )
        }
      />
    </Field>
  );
}

/** One line of a long list: its name, how much it holds, and the rest behind a click. */
export function Fold({
  title,
  count,
  open = false,
  search = "",
  children,
}: {
  title: ReactNode;
  count: string;
  /** Opens it, for a search that found something inside. */
  open?: boolean;
  /** That search: each new one opens it again, even closed by hand meanwhile. */
  search?: string;
  children: ReactNode;
}) {
  const [shown, setShown] = useState(open);
  useEffect(() => setShown(open), [open, search]);
  return (
    <details open={shown} onToggle={(event) => setShown(event.currentTarget.open)}>
      <summary>
        <ChevronRight size={15} aria-hidden />
        <span className="folds__name" title={typeof title === "string" ? title : undefined}>
          {title}
        </span>
        <span className="folds__count">{count}</span>
      </summary>
      {children}
    </details>
  );
}

export function Toggle({
  checked,
  onChange,
  label,
  description,
  disabled,
}: {
  checked: boolean;
  onChange: (value: boolean) => void;
  label: ReactNode;
  description?: string;
  disabled?: boolean;
}) {
  return (
    <label className={cn("toggle", disabled && "is-disabled")}>
      <span className="toggle__text">
        <span className="toggle__label">{label}</span>
        {description && <span className="hint">{description}</span>}
      </span>
      <input
        type="checkbox"
        role="switch"
        checked={checked}
        disabled={disabled}
        onChange={(event) => onChange(event.target.checked)}
      />
      <span className="switch" aria-hidden />
    </label>
  );
}

export function Segmented<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: Array<{ id: T; label: string }>;
  onChange: (value: T) => void;
}) {
  return (
    <div className="segmented" role="radiogroup" aria-label={label}>
      {options.map((option) => (
        <button
          type="button"
          key={option.id}
          role="radio"
          aria-checked={option.id === value}
          className={cn(option.id === value && "is-selected")}
          onClick={() => onChange(option.id)}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}
