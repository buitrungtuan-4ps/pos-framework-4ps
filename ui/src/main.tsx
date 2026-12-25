import { render } from "solid-js/web";

import { App } from "./App";
import "./app.css";

const root = document.getElementById("root");
if (root === null) {
  throw new Error("the #root element is missing from index.html");
}

// The component gallery (`./kit/gallery/Gallery.tsx`) answers `/__kit` outside production only.
// `import.meta.env.DEV` is the literal `false` in a production build, so the branch and the module
// it imports are dropped from `dist` (`docs/ui-ux.md` §2, "The component gallery").
if (import.meta.env.DEV && location.pathname === "/__kit") {
  void import("./kit/gallery/Gallery").then(({ Gallery, applyGalleryParams }) => {
    applyGalleryParams(location.search);
    render(() => <Gallery />, root);
  });
} else {
  render(() => <App />, root);
}
