// The built CSS carries every variable code reads (ADR-0320 decision 3, DS-2).
//
// Tailwind 4 emits a theme variable only when a utility uses it, so a value JavaScript reads with
// `getPropertyValue` can be in the token files and still missing from what ships. `device-class.ts`
// restated the two breakpoints for exactly that reason: the built CSS had no `--breakpoint-*`. The
// fix is to put such values where they are always emitted: plain `:root` properties in
// `packages/shared/styles/scale.css`, or theme variables in an `@theme static` block in `theme.css`.
// This gate checks that the fix holds after `vite build`:
//
// - every property `scale.css` declares on `:root`,
// - every theme variable an `@theme static` block declares, and
// - every `--name` that till code, or the package renderer and the kit package it draws with,
//   passes to `getPropertyValue` as a literal
//
// appears as a declaration in `dist/assets/*.css`. Run by `pnpm vars`, which `pnpm build` invokes
// after `vite build`.

import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const UI = fileURLToPath(new URL("..", import.meta.url));
const STYLES = `${UI}../packages/shared/styles`;
const CODE = [`${UI}src`, `${UI}../packages/package-renderer/src`, `${UI}../packages/ui-kit/src`];
const DIST = `${UI}dist/assets`;

/** Every file under `dir` whose name passes `keep`, as `[path, text]`. */
function files(dir, keep) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = `${dir}/${entry.name}`;
    if (entry.isDirectory()) {
      return files(path, keep);
    }
    return keep(entry.name) ? [[path, readFileSync(path, "utf8")]] : [];
  });
}

const uncommented = (css) => css.replace(/\/\*[\s\S]*?\*\//g, " ");
const declared = (body) => [...body.matchAll(/(--[\w-]+)\s*:/g)].map((match) => match[1]);

/** Each variable code may read, with where it comes from. */
const wanted = new Map();
const scale = uncommented(readFileSync(`${STYLES}/scale.css`, "utf8"));
for (const match of scale.matchAll(/:root\s*\{([^}]*)\}/g)) {
  for (const name of declared(match[1])) wanted.set(name, "scale.css");
}
const theme = uncommented(readFileSync(`${STYLES}/theme.css`, "utf8"));
for (const match of theme.matchAll(/@theme\s+static\s*\{([^}]*)\}/g)) {
  for (const name of declared(match[1])) wanted.set(name, "theme.css `@theme static`");
}
for (const dir of CODE) {
  for (const [path, text] of files(dir, (name) => /\.tsx?$/.test(name))) {
    for (const match of text.matchAll(/getPropertyValue\(\s*["'`](--[\w-]+)["'`]/g)) {
      wanted.set(match[1], path.slice(UI.length));
    }
  }
}

let built;
try {
  built = files(DIST, (name) => name.endsWith(".css")).map(([, text]) => text).join("\n");
} catch {
  console.error(`css-vars: no built CSS under ${DIST} — run \`vite build\` first`);
  process.exit(1);
}
if (built.length === 0 || wanted.size === 0) {
  console.error("css-vars: found no built CSS or no variable to look for, so this checked nothing");
  process.exit(1);
}

const missing = [...wanted].filter(([name]) => !new RegExp(`[{;\\s]${name}:`).test(built));
if (missing.length > 0) {
  console.error("\ncss-vars: the built CSS lacks variables code may read:");
  for (const [name, source] of missing) console.error(`  ${name} (from ${source})`);
  process.exit(1);
}
console.log(`css-vars: ok — the built CSS declares all ${wanted.size} variables code may read.`);
