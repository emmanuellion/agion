import type { ReactNode } from "react";
import type { Config } from "../../lib/types";
import { cn } from "../../lib/format";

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
  title: string;
  description?: string;
  children: ReactNode;
}) {
  return (
    <section className="section">
      <h3>{title}</h3>
      {description && <p className="section__desc">{description}</p>}
      <div className="section__body">{children}</div>
    </section>
  );
}

export function Field({
  label,
  hint,
  wide,
  children,
}: {
  label: string;
  hint?: string;
  wide?: boolean;
  children: ReactNode;
}) {
  return (
    <label className={cn("field", wide && "field--wide")}>
      <span className="field__label">{label}</span>
      {children}
      {hint && <span className="hint">{hint}</span>}
    </label>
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
  hint?: string;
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
