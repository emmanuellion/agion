import ReactDOM from "react-dom/client";
import { connect, knownKey } from "../../lib/remote";

/** Opens the server with the key known here, or asks for it until it is the right one. */
export async function enter() {
  const key = knownKey();
  let refused: string | null = null;
  if (key) {
    try {
      return await connect(key);
    } catch (cause) {
      refused = String(cause);
    }
  }
  const { AccessKey } = await import("./AccessKey");
  const box = document.body.appendChild(document.createElement("div"));
  const root = ReactDOM.createRoot(box);
  await new Promise<void>((open) =>
    root.render(<AccessKey refused={refused} onOpen={() => open()} />),
  );
  root.unmount();
  box.remove();
}

/** Shows what the server asks, over the interface and apart from it. */
export async function stayBeside() {
  const { Remote } = await import("./Remote");
  const box = document.body.appendChild(document.createElement("div"));
  ReactDOM.createRoot(box).render(<Remote />);
}
