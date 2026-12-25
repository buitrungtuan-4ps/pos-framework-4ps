// A console tab opened before a release asks for a screen's chunk by the old build's file name, which
// the new build no longer serves. The import then fails, and without this the screen stayed blank.
// Here the failure is recognised and turned into one state: "a new version is available, reload".
//
// Two ways it arrives: Vite's `vite:preloadError` event, fired when a chunk's preloaded dependency
// fails, and the rejected dynamic `import()` behind a `lazy()` screen, which reaches the route's
// error boundary (`components/RouteBoundary.tsx`).

import { createSignal } from "solid-js";

const [staleBuild, setStaleBuild] = createSignal(false);

/** Whether this tab has seen a chunk of its own build fail to load. */
export { staleBuild };

// The words each engine uses for a module script it could not fetch: Chromium, WebKit and Firefox,
// and Vite's own preload helper for a stylesheet.
const CHUNK_FAILURES = [
  /failed to fetch dynamically imported module/i,
  /importing a module script failed/i,
  /error loading dynamically imported module/i,
  /unable to preload css/i,
];

/** Whether `caught` is a chunk of this build that could not be loaded, rather than a screen's bug. */
export function isChunkLoadError(caught: unknown): boolean {
  if (!(caught instanceof Error)) return false;
  return caught.name === "ChunkLoadError" || CHUNK_FAILURES.some((pattern) => pattern.test(caught.message));
}

/** Marks this tab as running an older build than the server has. */
export function markStaleBuild(): void {
  setStaleBuild(true);
}

/**
 * Listens for `vite:preloadError` on `target` and marks the build stale instead of letting the error
 * surface as a broken screen. Returns the function that stops listening.
 */
export function listenForStaleBuild(target: EventTarget = window): () => void {
  const onPreloadError = (event: Event) => {
    event.preventDefault();
    markStaleBuild();
  };
  target.addEventListener("vite:preloadError", onPreloadError);
  return () => target.removeEventListener("vite:preloadError", onPreloadError);
}
