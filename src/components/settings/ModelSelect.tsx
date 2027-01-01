import { fullLabel, type ModelChoice, type ModelGroup } from "../../lib/models";
import { Select } from "../ui/Select";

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
    <Select
      value={value ? keyOf(value) : ""}
      onChange={(id) => onChange(choices.find((item) => keyOf(item) === id))}
      options={[
        { id: "", label: empty },
        // Its service may not answer right now: the choice stays visible.
        ...(value && !choices.some((item) => keyOf(item) === keyOf(value))
          ? [{ id: keyOf(value), label: `${value.model} (indisponible)` }]
          : []),
        ...groups.flatMap((group) =>
          group.models.map((item) => ({
            id: keyOf(item),
            label: fullLabel(item),
            group: group.name,
          })),
        ),
      ]}
    />
  );
}
