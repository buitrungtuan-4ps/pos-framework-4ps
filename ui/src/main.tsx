import { render } from "solid-js/web";

import { App } from "./App";
import "./app.css";
import { followFrameBlock } from "./lib/frame-block";

const root = document.getElementById("root");
if (root === null) {
  throw new Error("the #root element is missing from index.html");
}

// Before the first render, so a till that starts with the keyboard open draws at the right height.
followFrameBlock({
  get visualViewport() {
    return window.visualViewport;
  },
  get innerHeight() {
    return window.innerHeight;
  },
  root: document.documentElement,
});

render(() => <App />, root);
