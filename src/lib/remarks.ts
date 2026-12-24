/** What the user wrote about one line of a file, for the agent to correct. */
export interface Remark {
  id: number;
  path: string;
  /** "-" for a line the agent removed. */
  sign: string;
  /** Its place, from 0. */
  at: number;
  /** The line itself: finds it again once the file has changed. */
  line: string;
  text: string;
}

/** Row a remark goes under, the closest with the same text; -1 once the line is gone. */
export function rowOf(
  remark: Remark,
  rows: Array<{ sign: string; at: number }>,
  textOf: (row: { sign: string; at: number }) => string,
): number {
  let best = -1;
  rows.forEach((row, index) => {
    if ((row.sign === "-") !== (remark.sign === "-") || textOf(row) !== remark.line) return;
    if (best < 0 || Math.abs(row.at - remark.at) < Math.abs(rows[best].at - remark.at))
      best = index;
  });
  return best;
}

/** The message sent to the agent, one remark after the other, in the order of the files. */
export function remarksMessage(remarks: Remark[]): string {
  const sorted = [...remarks].sort((a, b) => a.path.localeCompare(b.path) || a.at - b.at);
  const parts = sorted.map(({ path, sign, at, line, text }) => {
    const place = sign === "-" ? "ligne supprimée" : `ligne ${at + 1}`;
    // Longer than any fence in the line, so the line cannot close it.
    const fence = "`".repeat(
      Math.max(3, ...(line.match(/`+/g) ?? []).map((run) => run.length + 1)),
    );
    return `**${path}**, ${place} :\n${fence}\n${line}\n${fence}\n${text}`;
  });
  return `Mes remarques sur tes modifications, à corriger :\n\n${parts.join("\n\n")}`;
}
