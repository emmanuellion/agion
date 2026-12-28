import { useEffect, useId, useState } from "react";
import mermaid from "mermaid";
import { openUrl } from "@tauri-apps/plugin-opener";
import { errorMessage } from "../../lib/api";
import { Dialog } from "../ui/Dialog";

/** The colours of the interface, which Mermaid needs as plain values. */
function colours(): Record<string, string> {
  const style = getComputedStyle(document.documentElement);
  const read = (name: string) => style.getPropertyValue(name).trim();
  const wanted = {
    background: "--bg",
    primaryColor: "--surface",
    primaryBorderColor: "--line-strong",
    primaryTextColor: "--text",
    secondaryColor: "--bg-side",
    tertiaryColor: "--bg-raised",
    lineColor: "--text-2",
    edgeLabelBackground: "--bg",
    textColor: "--text",
    noteBkgColor: "--surface-strong",
    noteTextColor: "--text",
    noteBorderColor: "--line-strong",
  };
  return Object.fromEntries(
    Object.entries(wanted)
      .map(([name, token]) => [name, read(token)])
      .filter(([, value]) => value.startsWith("#")),
  );
}

/** Changes with the look of the interface: the drawing has its colours in it. */
function useLook(): string {
  const read = () => {
    const { theme, palette } = document.documentElement.dataset;
    return `${theme} ${palette}`;
  };
  const [look, setLook] = useState(read);
  useEffect(() => {
    const observer = new MutationObserver(() => setLook(read()));
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-theme", "data-palette"],
    });
    return () => observer.disconnect();
  }, []);
  return look;
}

/** A Mermaid diagram, drawn. One that cannot be shows its text and the reason. */
export default function Diagram({ source }: { source: string }) {
  const id = `schema-${useId().replace(/\W/g, "")}`;
  const look = useLook();
  const [svg, setSvg] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [text, setText] = useState(false);
  const [large, setLarge] = useState(false);

  useEffect(() => {
    let current = true;
    setError(null);
    mermaid.initialize({
      startOnLoad: false,
      // The text comes from a model: no script, no HTML of its own.
      securityLevel: "strict",
      suppressErrorRendering: true,
      theme: "base",
      themeVariables: {
        ...colours(),
        darkMode: look.startsWith("dark"),
        fontSize: "14px",
        useGradient: false,
        dropShadow: "none",
      },
      fontFamily: getComputedStyle(document.body).fontFamily,
    });
    mermaid.render(id, source).then(
      (drawn) => current && setSvg(drawn.svg),
      (cause) => current && setError(errorMessage(cause)),
    );
    return () => {
      current = false;
    };
  }, [id, source, look]);

  const code = (
    <pre className="code-block">
      <code>{source}</code>
    </pre>
  );
  if (error) {
    return (
      <div className="diagram">
        {code}
        <p className="diagram__error" title={error}>
          Ce schéma Mermaid contient une erreur : il reste affiché en texte.
        </p>
      </div>
    );
  }
  if (!svg) return code;
  const drawing = (
    <div
      className="diagram__drawing"
      role="img"
      aria-label="Schéma"
      // A link in the drawing would replace the whole window.
      onClick={(event) => {
        const link = (event.target as Element).closest("a");
        if (!link) return;
        event.preventDefault();
        const href = link.getAttribute("href") ?? link.getAttribute("xlink:href");
        if (href && /^https?:/i.test(href)) void openUrl(href);
      }}
      dangerouslySetInnerHTML={{ __html: svg }}
    />
  );
  return (
    <figure className="diagram">
      {text ? code : drawing}
      <figcaption>
        <button type="button" className="ghost" onClick={() => setText((value) => !value)}>
          {text ? "Voir le schéma" : "Voir le texte"}
        </button>
        {!text && (
          <button type="button" className="ghost" onClick={() => setLarge(true)}>
            Agrandir
          </button>
        )}
      </figcaption>
      {large && (
        <Dialog label="Schéma" onClose={() => setLarge(false)} className="diagram-large">
          {drawing}
          <div className="dialog__actions">
            <button type="button" className="button" onClick={() => setLarge(false)}>
              Fermer
            </button>
          </div>
        </Dialog>
      )}
    </figure>
  );
}
