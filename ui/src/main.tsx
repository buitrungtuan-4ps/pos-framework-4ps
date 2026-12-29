import { render } from "solid-js/web";

import { App } from "./App";
import "./app.css";
import { prefetchLanguages, ready } from "./i18n";
import { followFrameBlock } from "./lib/frame-block";
// Each writes this device's choice onto the root when it loads, before the first render.
import "./lib/text-scale";
import "./lib/theme";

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

// The component gallery (`./kit/gallery/Gallery.tsx`) answers `/__kit` outside production only.
// `import.meta.env.DEV` is the literal `false` in a production build, so the branch and the module
// it imports are dropped from `dist` (`docs/ui-ux.md` §2, "The component gallery").
if (import.meta.env.DEV && location.pathname === "/__kit") {
  void import("./kit/gallery/Gallery").then(({ Gallery, applyGalleryParams }) => {
    applyGalleryParams(location.search);
    render(() => <Gallery />, root);
  });
} else {
  // The language this device starts in is loaded before the first render, so the till never draws
  // in English first; the others are fetched when it is next idle (`./i18n/index.ts`).
  void ready().then(() => {
    render(() => <App />, root);
    prefetchLanguages();
  });
}
