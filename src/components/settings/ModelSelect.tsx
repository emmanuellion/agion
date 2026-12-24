import { choiceLabel, type ModelChoice, type ModelGroup } from "../../lib/models";

const keyOf = (item: { profile: string; model: string }) => `${item.profile} ${item.model}`;

/** Every model that can be picked, by connection. Empty: none is. */
export function ModelSelect({
  value,
  groups,
  empty,
  onChange,
}: {
  value: { profile: string; model: string } | null;
  groups: ModelGroup[];
  /** What the list says when no model is picked. */
  empty: string;
  onChange: (choice: ModelChoice | undefined) => void;
}) {
  const choices = groups.flatMap((group) => group.models);
  return (
    <select
      value={value ? keyOf(value) : ""}
      onChange={(event) => onChange(choices.find((item) => keyOf(item) === event.target.value))}
    >
      <option value="">{empty}</option>
      {/* Its service may not answer right now: the choice stays visible. */}
      {value && !choices.some((item) => keyOf(item) === keyOf(value)) && (
        <option value={keyOf(value)}>{value.model} (indisponible)</option>
      )}
      {groups.map((group) => (
        <optgroup key={group.id} label={group.name}>
          {group.models.map((item) => (
            <option key={keyOf(item)} value={keyOf(item)}>
              {choiceLabel(item)}
            </option>
          ))}
        </optgroup>
      ))}
    </select>
  );
}
