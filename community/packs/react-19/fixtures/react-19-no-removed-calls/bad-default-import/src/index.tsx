import React from "react";
import ReactDOM from "react-dom";
import { App } from "./app";

export function start(element: HTMLElement) {
  ReactDOM.render(<App />, element);
}
