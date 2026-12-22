import { createPortal } from "react-dom";
import { createRoot } from "react-dom/client";
import { App } from "./app";

export function start(element: HTMLElement) {
  const root = createRoot(element);
  root.render(<App />);
  return () => root.unmount();
}

export function Overlay({ children }: { children: React.ReactNode }) {
  return createPortal(children, document.body);
}
