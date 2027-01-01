import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ToastKind } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { useDismiss } from "../../hooks/useDismiss";

const SAVE = "agion-save-picture";

interface Picture {
  path: string;
  sessionId: string | null;
}

/** Asks where to put a copy of a picture of the conversation. */
export const savePicture = (path: string, sessionId: string | null) =>
  window.dispatchEvent(new CustomEvent<Picture>(SAVE, { detail: { path, sessionId } }));

/** Marks an `<img>` as one of these files, for its menu. */
export const pictureFile = (path: string, sessionId: string | null) => ({
  "data-file": path,
  "data-session": sessionId ?? undefined,
});

/** The picture as a PNG, the only kind a clipboard surely takes. */
async function asPng(image: HTMLImageElement): Promise<Blob> {
  const canvas = document.createElement("canvas");
  canvas.width = image.naturalWidth;
  canvas.height = image.naturalHeight;
  canvas.getContext("2d")?.drawImage(image, 0, 0);
  return new Promise((resolve, reject) =>
    canvas.toBlob((blob) => (blob ? resolve(blob) : reject("Image illisible.")), "image/png"),
  );
}

/**
 * The menu of a right click on a picture. That of the webview saves it without
 * asking where.
 */
export function PictureMenu({ toast }: { toast: (kind: ToastKind, text: string) => void }) {
  const [menu, setMenu] = useState<{ image: HTMLImageElement; x: number; y: number } | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setMenu(null), []);
  useDismiss(root, menu !== null, close);

  useEffect(() => {
    const onMenu = (event: MouseEvent) => {
      const at = event.target instanceof Element ? event.target : null;
      // The press lands on the button around it as often as on the picture.
      const image = at?.closest("img") ?? at?.closest("button")?.querySelector("img[data-file]");
      if (!(image instanceof HTMLImageElement) || !image.dataset.file) return;
      event.preventDefault();
      // From the keyboard there is no pointer: under the corner of the picture.
      const box = image.getBoundingClientRect();
      const pointed = event.clientX > 0 || event.clientY > 0;
      setMenu({
        image,
        x: pointed ? event.clientX : box.left,
        y: pointed ? event.clientY : box.top,
      });
    };
    const onSave = (event: Event) => {
      const { path, sessionId } = (event as CustomEvent<Picture>).detail;
      api.saveCopy(path, sessionId).then(
        (saved) => saved && toast("success", `Image enregistrée : ${saved}`),
        (cause) => toast("error", errorMessage(cause)),
      );
    };
    window.addEventListener("contextmenu", onMenu);
    window.addEventListener(SAVE, onSave);
    window.addEventListener("resize", close);
    return () => {
      window.removeEventListener("contextmenu", onMenu);
      window.removeEventListener(SAVE, onSave);
      window.removeEventListener("resize", close);
    };
  }, [toast, close]);

  // Whole in the window, whatever corner was clicked.
  useLayoutEffect(() => {
    const el = root.current;
    if (!el || !menu) return;
    el.style.left = `${Math.max(8, Math.min(menu.x, window.innerWidth - el.offsetWidth - 8))}px`;
    el.style.top = `${Math.max(8, Math.min(menu.y, window.innerHeight - el.offsetHeight - 8))}px`;
  }, [menu]);

  if (!menu) return null;
  const { image } = menu;
  const save = () => {
    close();
    savePicture(image.dataset.file!, image.dataset.session ?? null);
  };
  const copy = () => {
    close();
    // The picture is given as a promise: Safari wants the writing to start in the click.
    Promise.resolve()
      .then(() => navigator.clipboard.write([new ClipboardItem({ "image/png": asPng(image) })]))
      .then(
        () => toast("success", "Image copiée."),
        () => toast("error", "Copie de l'image impossible."),
      );
  };
  return (
    <div
      ref={root}
      className="row-menu picture-menu"
      role="menu"
      aria-label="Image"
      onKeyDown={(event) => {
        if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
        event.preventDefault();
        const rows = [...event.currentTarget.querySelectorAll("button")];
        const other = rows.find((row) => row !== document.activeElement);
        other?.focus();
      }}
    >
      <button type="button" role="menuitem" className="menu__item" autoFocus onClick={save}>
        Enregistrer sous…
      </button>
      <button type="button" role="menuitem" className="menu__item" onClick={copy}>
        Copier l'image
      </button>
    </div>
  );
}
