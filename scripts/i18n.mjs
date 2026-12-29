/**
 * The interface is written in French, and each French text is the key of its
 * translation. This finds the texts of a source file and, at build time, turns
 * the ones that have a translation into a call that picks the language: the
 * components stay plain French, with no key to invent nor to keep in step.
 *
 * A sentence cut by values or tags is one text, « {0} fichiers modifiés » : its
 * translation can put them in another order.
 */
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import ts from "typescript";

const RUNTIME = fileURLToPath(new URL("../src/lib/i18n.ts", import.meta.url));
const DICTIONARY = fileURLToPath(new URL("../src/locales/en.json", import.meta.url));

const ENTITIES = { nbsp: "\u00a0", amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };
const LETTERS = /\p{L}{2}/u;
/** A string that reads like French, and not like a class name or an identifier. */
const FRENCH = /[éèêàçùôîâœ’«»]|\p{L}'\p{L}|^[A-ZÀ-Ý][a-zà-ÿ]+(\s|$|\p{P})|…|\p{L}{2,} \p{L}{2,}/u;
/** Attributes whose text is never read by anyone. */
const SILENT = new Set(["className", "key", "type", "role", "id", "name", "href", "src", "d"]);

/** What JSX shows of a text: lines trimmed and joined, entities read. */
function cooked(raw) {
  const lines = raw.split(/\r?\n/);
  return lines
    .map((line, index) => {
      let text = line;
      if (index > 0) text = text.trimStart();
      if (index < lines.length - 1) text = text.trimEnd();
      return text;
    })
    .filter(Boolean)
    .join(" ")
    .replace(/&(\w+);/g, (all, name) => ENTITIES[name] ?? all);
}

const isSpace = (child) =>
  ts.isJsxExpression(child) && child.expression && ts.isStringLiteral(child.expression);

/**
 * The children of an element, cut where the text does not run on: an icon on
 * its own line then « Annuler » are two things, « il reste <b>3</b> fichiers » is one.
 */
function runs(children) {
  const found = [];
  let run = null;
  const close = () => {
    if (run) found.push(run);
    run = null;
  };
  let edge = false; // the last thing seen ended with a line break, trimmed away
  for (const child of children) {
    if (ts.isJsxExpression(child) && !child.expression) continue;
    const text = ts.isJsxText(child)
      ? cooked(child.text)
      : isSpace(child)
        ? child.expression.text
        : null;
    if (text === "") {
      // White space with a line break: seen by nobody, but it separates.
      edge = true;
      continue;
    }
    const raw = ts.isJsxText(child) ? child.text : "";
    const before = edge || /^\s*\n/.test(raw);
    if (run && before) {
      const last = run.key.at(-1);
      const joined =
        /\s$/.test(last) || /[(«]$/.test(last) || (text && /^[\s.,;:!?)»…]/.test(text));
      if (!joined) close();
    }
    run ??= { key: [], args: [], start: child.getFullStart(), end: 0 };
    if (text === null) {
      run.key.push(`{${run.args.length}}`);
      run.args.push(ts.isJsxExpression(child) ? child.expression : child);
    } else run.key.push(text);
    run.end = child.getEnd();
    edge = /\n\s*$/.test(raw);
  }
  close();
  return found.map((one) => ({ ...one, key: one.key.join("") }));
}

/**
 * Walks a file. `swap(key, kind)` says whether a text is replaced; the result
 * is the new source, or null when nothing changed.
 */
function rewrite(file, code, swap) {
  const source = ts.createSourceFile(
    file,
    code,
    ts.ScriptTarget.Latest,
    true,
    file.endsWith("x") ? ts.ScriptKind.TSX : ts.ScriptKind.TS,
  );
  let changed = false;
  const lines = (text) => text.split("\n").length;
  /** Same number of lines as before: an error still points at the right one. */
  const call = (name, key, args, from, to) => {
    changed = true;
    const inside = [JSON.stringify(key), ...args.map(out)].join(", ");
    const missing = lines(code.slice(from, to)) - lines(inside);
    return `${name}(${inside}${"\n".repeat(Math.max(0, missing))})`;
  };

  /** The source from `from` to `to`, with the parts in `edits` replaced. */
  const patched = (from, to, edits) => {
    let text = "";
    let at = from;
    for (const [start, end, value] of edits) {
      text += code.slice(at, start) + value;
      at = end;
    }
    return text + code.slice(at, to);
  };

  function out(node) {
    const start = node.getStart(source);
    const end = node.getEnd();
    const parent = node.parent;
    if (
      ts.isImportDeclaration(node) ||
      ts.isExportDeclaration(node) ||
      ts.isTypeNode(node) ||
      ts.isTypeAliasDeclaration(node) ||
      ts.isInterfaceDeclaration(node)
    )
      return code.slice(start, end);

    if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) {
      const attribute = ts.isJsxAttribute(parent) ? parent.name.getText(source) : null;
      const named =
        (ts.isPropertyAssignment(parent) && parent.name === node) ||
        ts.isTaggedTemplateExpression(parent) ||
        (attribute && SILENT.has(attribute));
      // plural(3, "fichier"): a word on its own, which nothing else tells from an identifier.
      const counted = ts.isCallExpression(parent) && parent.expression.getText(source) === "plural";
      const kind = attribute ? "attribute" : counted ? "word" : "string";
      if (named || !swap(node.text, kind)) return code.slice(start, end);
      const value = call("__t", node.text, [], start, end);
      return attribute ? `{${value}}` : value;
    }

    if (ts.isTemplateExpression(node) && !ts.isTaggedTemplateExpression(parent)) {
      const key =
        node.head.text +
        node.templateSpans.map((span, index) => `{${index}}${span.literal.text}`).join("");
      if (swap(key, "template"))
        return call(
          "__t",
          key,
          node.templateSpans.map((span) => span.expression),
          start,
          end,
        );
    }

    const edits = [];
    const taken = new Set();
    if (ts.isJsxElement(node) || ts.isJsxFragment(node)) {
      for (const run of runs(node.children)) {
        const key = run.key.trim();
        if (!swap(key, "jsx")) continue;
        const pad = (space) => (space ? `{${JSON.stringify(space)}}` : "");
        const [, left, right] = /^(\s*)[^]*?(\s*)$/.exec(run.key);
        const value = call(run.args.length ? "__x" : "__t", key, run.args, run.start, run.end);
        edits.push([run.start, run.end, `${pad(left)}{${value}}${pad(right)}`]);
        for (const child of node.children)
          if (child.getFullStart() >= run.start && child.getEnd() <= run.end) taken.add(child);
      }
    }
    ts.forEachChild(node, (child) => {
      if (taken.has(child) || ts.isJsxText(child)) return;
      const from = child.getStart(source);
      const value = out(child);
      if (value !== code.slice(from, child.getEnd())) edits.push([from, child.getEnd(), value]);
    });
    edits.sort((a, b) => a[0] - b[0]);
    return edits.length ? patched(start, end, edits) : code.slice(start, end);
  }

  const body = out(source);
  return changed ? body + code.slice(source.getEnd()) : null;
}

/** The texts of a file that a reader would see: what the dictionary must hold. */
export function textsOf(file, code) {
  const found = new Map();
  rewrite(file, code, (key, kind) => {
    if (!LETTERS.test(key.replace(/\{\d+\}/g, ""))) return false;
    const read = kind === "jsx" || kind === "word" || FRENCH.test(key);
    if (read && !found.has(key)) found.set(key, kind);
    // Read as replaced or not, so the texts inside a sentence are seen too.
    return kind === "jsx" || (kind === "template" && read);
  });
  return found;
}

/** The Vite plugin. Without a dictionary loaded, the calls give the French back. */
export function translated() {
  let known = {};
  return {
    name: "agion-i18n",
    enforce: "pre",
    buildStart() {
      this.addWatchFile(DICTIONARY);
      known = JSON.parse(readFileSync(DICTIONARY, "utf8"));
    },
    transform(code, id) {
      const file = id.split("?")[0];
      if (!/\/src\/.*\.tsx?$/.test(file) || /node_modules|\.test\.tsx?$/.test(file)) return null;
      if (file === RUNTIME) return null;
      const body = rewrite(file, code, (key) => Object.hasOwn(known, key));
      if (body === null) return null;
      const runtime = JSON.stringify(RUNTIME);
      return { code: `import { t as __t, x as __x } from ${runtime}; ${body}`, map: null };
    },
  };
}
