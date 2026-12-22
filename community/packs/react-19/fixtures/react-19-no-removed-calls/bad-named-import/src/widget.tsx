import { unmountComponentAtNode } from "react-dom";

export function close(element: HTMLElement) {
  unmountComponentAtNode(element);
  element.remove();
}
