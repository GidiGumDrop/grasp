import * as ReactDOM from "react-dom";
import type { Component } from "react";

export function focus(component: Component) {
  const node = ReactDOM.findDOMNode(component);
  if (node instanceof HTMLElement) node.focus();
}
