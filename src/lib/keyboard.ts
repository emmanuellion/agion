/** Whether the keys typed go to this element: a field, the terminal, a title being edited. */
export function isEditable(element: Element | null): boolean {
  return (
    element instanceof HTMLElement &&
    (element.isContentEditable ||
      element.matches('textarea, select, input:not([type="checkbox"], [type="radio"])'))
  );
}

/** Whether a dialog or a menu is open: it has the keys first. */
export const hasOverlay = () =>
  document.querySelector('[role="dialog"], [role="menu"], [role="listbox"]') !== null;

/** An Escape that nothing on screen has a better use for. `field`: the box it may be typed in. */
export function isFreeEscape(event: KeyboardEvent, field: Element | null): boolean {
  if (event.key !== "Escape" || event.defaultPrevented || event.repeat || event.isComposing)
    return false;
  if (hasOverlay() || document.querySelector('[role="alertdialog"]')) return false;
  const active = document.activeElement;
  return active === field || !isEditable(active);
}
