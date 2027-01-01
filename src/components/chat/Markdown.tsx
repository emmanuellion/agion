import { Fragment, Suspense, lazy, memo, useMemo } from "react";
import ReactMarkdown, { defaultUrlTransform, type Components, type Options } from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import type { Plugin } from "unified";
import { openUrl } from "@tauri-apps/plugin-opener";
import { markdownPieces } from "../../lib/markdownPieces";
import { normalizeMath } from "../../lib/math";
import { isMedia } from "../../lib/work";
import { CodeBlock, CopyBox } from "./CodeBlock";
import { LocalMedia } from "./Media";

/** Loaded at the first formula and the first diagram: most answers have none. */
const Formula = lazy(() => import("./Formula"));
const Diagram = lazy(() => import("./Diagram"));

type HastNode = {
  type: string;
  tagName?: string;
  value?: string;
  properties?: Record<string, unknown>;
  children?: HastNode[];
  position?: { start: { offset?: number }; end: { offset?: number } };
};

type WalkContext = { pre: boolean; link: boolean; code: boolean };

const EXTENSIONS =
  "md|markdown|txt|docx?|xlsx?|pptx?|pdf|html?|css|jsx?|tsx?|json|ya?ml|csv|py|rs|go|java|sh|png|jpe?g|webp|svg|gif|avif|bmp|mp3|wav|ogg|opus|m4a|flac|mp4|webm|mov|zip";
const EXT_RE = new RegExp(`\\.(?:${EXTENSIONS})$`, "i");
const ABSOLUTE_RE =
  /(?<![\w.:/])(?:~\/|\/)[^\s<>"'`]+|(?<![\w])(?:[A-Za-z]:\\[^\s<>"'`]+)|(?<![\w])(?:\\\\[^\s<>"'`]+)/g;
const EXTENSION_PATH_RE = new RegExp(
  `(?<![\\w./])([\\w@+-][\\w.@+-]*\\.(?:${EXTENSIONS}))(?![A-Za-z0-9])`,
  "gi",
);
const RELATIVE_DIRECTORY_RE = /(?<![\w./])((?:[\w.@+-]+\/)+[\w.@+-]+)/g;
// Outside code, a bare "Node.js" or "config.json" is prose: a file needs a folder separator.
const RELATIVE_FILE_RE = new RegExp(
  `(?<![\\w./\\\\])((?:[\\w.@+-]+[\\\\/])+[\\w.@+-]+\\.(?:${EXTENSIONS}))(?![A-Za-z0-9])`,
  "gi",
);

function trimTrailingPunctuation(value: string): string {
  return value.replace(/[.,;:!?]+$/, "").replace(/[)\]}>]+$/, "");
}

function looksLikePath(value: string, inCode: boolean): boolean {
  const trimmed = trimTrailingPunctuation(value.trim());
  if (!trimmed || /^https?:\/\//i.test(trimmed)) return false;
  if (/^(?:~\/|\/|[A-Za-z]:\\|\\\\)/.test(trimmed)) return true;
  if (EXT_RE.test(trimmed)) return true;
  if (inCode && /^[\w.@+-]+(?:\/[\w.@+-]+)+$/.test(trimmed)) return true;
  return false;
}

function findPaths(
  text: string,
  inCode: boolean,
): Array<{ start: number; end: number; path: string }> {
  // In inline code, the whole content may be a path with spaces.
  if (inCode) {
    const trimmed = text.trim();
    if (looksLikePath(trimmed, true)) {
      const start = text.indexOf(trimmed);
      return [{ start, end: start + trimmed.length, path: trimmed }];
    }
  }

  const found: Array<{ start: number; end: number; path: string }> = [];
  const patterns = inCode
    ? [ABSOLUTE_RE, EXTENSION_PATH_RE, RELATIVE_DIRECTORY_RE]
    : [ABSOLUTE_RE, RELATIVE_FILE_RE];

  for (const pattern of patterns) {
    for (const match of text.matchAll(pattern)) {
      const raw = trimTrailingPunctuation(match[0]);
      if (!raw) continue;
      const start = match.index ?? 0;
      const end = start + raw.length;
      if (found.some((item) => start < item.end && end > item.start)) continue;
      if (!looksLikePath(raw, inCode)) continue;
      found.push({ start, end, path: raw });
    }
  }

  return found.sort((a, b) => a.start - b.start);
}

function localLink(path: string): HastNode {
  return {
    type: "element",
    tagName: "a",
    properties: {
      href: `#agion-path=${encodeURIComponent(path)}`,
      className: ["local-path"],
      title: "Ouvrir ce chemin",
    },
    children: [{ type: "text", value: path }],
  };
}

function replaceText(parent: HastNode, index: number, text: string, inCode: boolean) {
  const paths = findPaths(text, inCode);
  if (paths.length === 0) return;

  const children: HastNode[] = [];
  let cursor = 0;
  for (const path of paths) {
    if (path.start > cursor) {
      children.push({ type: "text", value: text.slice(cursor, path.start) });
    }
    children.push(localLink(path.path));
    cursor = path.end;
  }
  if (cursor < text.length) {
    children.push({ type: "text", value: text.slice(cursor) });
  }
  parent.children?.splice(index, 1, ...children);
}

const classesOf = (node: HastNode) => {
  const names = node.properties?.className;
  return Array.isArray(names) ? names : [];
};

function walk(node: HastNode, context: WalkContext) {
  if (!node.children) return;
  const tag = node.tagName;
  if (tag === "a" || tag === "pre" || tag === "script" || tag === "style") return;
  if (tag === "code" && classesOf(node).includes("language-math")) return;

  const next: WalkContext = {
    pre: context.pre,
    link: context.link,
    code: context.code || tag === "code",
  };

  for (let index = 0; index < node.children.length; index += 1) {
    const child = node.children[index];
    if (child.type === "text" && child.value) {
      replaceText(node, index, child.value, next.code);
    } else {
      walk(child, next);
    }
  }
}

const rehypeLocalPaths: Plugin = () => {
  return (tree) => {
    walk(tree as unknown as HastNode, { pre: false, link: false, code: false });
  };
};

/** Gives each quote its own Markdown, without the `>`, for the button that copies it. */
const rehypeQuotes: Plugin = () => {
  return (tree, file) => {
    const source = String(file);
    const visit = (node: HastNode) => {
      if (node.tagName !== "blockquote") return node.children?.forEach(visit);
      // A quote inside this one is copied with it.
      const text = source
        .slice(node.position?.start.offset ?? 0, node.position?.end.offset ?? 0)
        .replace(/^[ \t]*> ?/gm, "")
        .trim();
      node.properties = { ...node.properties, dataSource: text };
    };
    visit(tree as unknown as HastNode);
  };
};

/**
 * Path of a picture or a sound of this computer, or null. A network path is
 * refused: reading it by itself would send the user's identity to that machine.
 */
function mediaPath(src: string): string | null {
  let path = src;
  try {
    path = decodeURIComponent(src);
  } catch {
    /* keep the encoded value */
  }
  path = path.replace(/^file:\/\/\/(?=[A-Za-z]:)|^file:\/\/(?=\/)/i, "");
  if (/^[\\/][\\/?]/.test(path) || /^[a-z][\w+.-]+:/i.test(path)) return null;
  return isMedia(path) ? path : null;
}

const REMARK: Options["remarkPlugins"] = [remarkGfm, [remarkMath, { singleDollarTextMath: false }]];
const REHYPE: Options["rehypePlugins"] = [rehypeQuotes, rehypeLocalPaths];
// "C:" reads as an unknown protocol; `img` sorts out what it may load.
const urlTransform: Options["urlTransform"] = (url, key) =>
  key === "src" ? url : defaultUrlTransform(url);

/** Memoised: reading Markdown is slow, and only the end of an answer being written changes. */
const Piece = memo(function Piece({ text, components }: { text: string; components: Components }) {
  return (
    <ReactMarkdown
      remarkPlugins={REMARK}
      rehypePlugins={REHYPE}
      urlTransform={urlTransform}
      components={components}
    >
      {text}
    </ReactMarkdown>
  );
});

export function Markdown({
  children,
  onOpenPath,
  live = false,
}: {
  children: string;
  onOpenPath?: (path: string) => void;
  /** Still being written. */
  live?: boolean;
}) {
  // Kept between renders: otherwise a picture is read again at each streamed word.
  const components = useMemo<Components>(
    () => ({
      a({ href, children: linkChildren }) {
        const localPrefix = "#agion-path=";
        if (href?.startsWith(localPrefix)) {
          let path = href.slice(localPrefix.length);
          try {
            path = decodeURIComponent(path);
          } catch {
            /* keep the encoded value */
          }
          return (
            <a
              href={href}
              className="local-path"
              title="Ouvrir ce chemin"
              onClick={(event) => {
                event.preventDefault();
                onOpenPath?.(path);
              }}
            >
              {linkChildren}
            </a>
          );
        }

        const external = href?.startsWith("http") ?? false;
        return (
          <a
            href={href}
            target="_blank"
            rel="noreferrer noopener"
            onClick={(event) => {
              event.preventDefault();
              if (external && href) void openUrl(href);
            }}
          >
            {linkChildren}
          </a>
        );
      },
      code({ className, children: codeChildren }) {
        const plain = <code className={className}>{codeChildren}</code>;
        if (!className?.includes("math-inline")) return plain;
        return (
          <Suspense fallback={plain}>
            <Formula source={String(codeChildren)} block={false} />
          </Suspense>
        );
      },
      pre({ children: preChildren, node }) {
        const code = node?.children[0] as HastNode | undefined;
        const classes = code ? classesOf(code) : [];
        const source = code?.children?.[0]?.value ?? "";
        const text = source.trim();
        const plain = <CodeBlock text={source.replace(/\n$/, "")}>{preChildren}</CodeBlock>;
        if (classes.includes("math-display")) {
          return (
            <Suspense fallback={plain}>
              <Formula source={text} block />
            </Suspense>
          );
        }
        // Half a diagram cannot be drawn: its text shows until the answer is complete.
        if (!live && text && classes.includes("language-mermaid")) {
          return (
            <Suspense fallback={plain}>
              <Diagram source={text} />
            </Suspense>
          );
        }
        return plain;
      },
      blockquote({ children: quoted, node }) {
        const quote = <blockquote>{quoted}</blockquote>;
        const text = node?.properties.dataSource;
        return typeof text === "string" ? <CopyBox text={text}>{quote}</CopyBox> : quote;
      },
      table({ children: rows }) {
        return (
          <div className="table-box">
            <table>{rows}</table>
          </div>
        );
      },
      img({ src, alt }) {
        const href = typeof src === "string" ? src : undefined;
        const path = href ? mediaPath(href) : null;
        if (path) {
          const name = alt?.trim() || path.split(/[\\/]/).pop();
          return <LocalMedia path={path} label={name} onOpenPath={onOpenPath} />;
        }
        const label = alt?.trim() || "Image";
        return (
          <a
            href={href}
            className="md-image"
            target="_blank"
            rel="noreferrer noopener"
            onClick={(event) => {
              event.preventDefault();
              if (href?.startsWith("http")) {
                void openUrl(href);
              }
            }}
          >
            {label} (image non chargée)
          </a>
        );
      },
    }),
    [onOpenPath, live],
  );
  const pieces = useMemo(() => {
    const text = normalizeMath(children);
    return live ? markdownPieces(text) : [text];
  }, [children, live]);
  return (
    <div className="markdown">
      {pieces.map((text, index) => (
        <Fragment key={index}>
          {/* As between two blocks of a same piece. */}
          {index > 0 && "\n"}
          <Piece text={text} components={components} />
        </Fragment>
      ))}
    </div>
  );
}
