// The UX step budget (roadmap-v3 Q7, `docs/ui-ux.md` §6, design principle 1 "dễ sử dụng").
//
// The principle the budget defends: "a normal operator sells without training". `docs/ui-ux.md` §6
// states it as a rule — a common action takes at most two taps from the role's home screen, a rare
// one at most three — and a rule nothing measures is a rule that decays one convenient extra dialog
// at a time.
//
// Each task in `step-tasks.mjs` declares the taps it takes, and every declared tap is **resolved
// against the source**: the route must exist in the screen table (`src/state/screens.ts`, joined
// to its component in App.tsx), its screen must exist, the named action
// must actually be invoked by an interactive element on that screen, and that element must carry
// `data-step="<action>"`. The task's outcome is resolved the same way — its screen must carry a
// `data-outcome="<mark>"` element for the browser gate to wait on. A tap or an outcome may live in a
// `part`, a component file the screen imports, and is then looked for there (`step-scan.mjs`). So the declaration cannot drift
// from the code by renaming or deleting a handler, and it cannot claim a flow that was never built.
// Run by `pnpm steps`, which `pnpm build` invokes, so the `ui` CI job fails on a breach.
//
// # What this gate does not prove, and who does
//
// It cannot see a tap nobody declared. Add a required confirm dialog to the pay flow and leave the
// declaration alone, and this script stays green while the flow is one tap worse — a question about
// the rendered page, not about the syntax tree, so no amount of static resolution closes it
// ([ADR-0109](../../docs/adr/0109-counting-the-taps-an-operator-makes.md)).
//
// `tests/replay.spec.mjs` closes it, by clicking the same declared taps in a browser against a real
// edge and asserting the flow still reaches its outcome. The two gates lock together and neither is
// sufficient alone: this one requires each resolved element to carry `data-step="<action>"`, so an
// attribute cannot name a handler that does not exist; the browser one finds the element by that
// attribute, so an attribute cannot point at something unreachable. This script is also the faster
// half — it needs no browser and catches a rename the harness would only report as a missing
// element.

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import ts from "typescript";

import { parse, parseError, scanPart, tapActions } from "./step-scan.mjs";

// The one declaration both gates read. Shared rather than duplicated: a flow that grows a step says
// so in a single place, and the browser harness cannot drift from the numbers this script enforces.
import { TASKS } from "./step-tasks.mjs";

const SRC = fileURLToPath(new URL("../src", import.meta.url));

/** Reads a source file, or exits naming the file the declaration pointed at. */
function read(path) {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return null;
  }
}

/** A parsed source file, or the process ends saying which file could not be read or parsed. */
function parsedOrExit(path, label) {
  const text = read(path);
  if (text === null) {
    console.error(`step-budget: cannot read ${label}, so no route can be resolved`);
    process.exit(1);
  }
  const source = parse(path, text);
  const broken = parseError(source);
  if (broken !== null) {
    console.error(`step-budget: ${label} does not parse (${broken}), so no route can be resolved`);
    process.exit(1);
  }
  return source;
}

/** The object literal `const <name> = { … }` holds, through any `as` or `satisfies`. */
function objectNamed(source, name) {
  let found = null;
  const walk = (node) => {
    if (ts.isVariableDeclaration(node) && node.name.getText() === name && node.initializer) {
      let value = node.initializer;
      while (ts.isAsExpression(value) || ts.isSatisfiesExpression(value)) {
        value = value.expression;
      }
      if (ts.isObjectLiteralExpression(value)) {
        found = value;
      }
    }
    ts.forEachChild(node, walk);
  };
  walk(source);
  return found;
}

/**
 * `path` → `component` for every screen the till routes: the path from `SCREENS` in
 * `src/state/screens.ts`, and the component from `COMPONENTS` in `App.tsx`, joined by screen id.
 */
function routeTable() {
  const table = parsedOrExit(`${SRC}/state/screens.ts`, "src/state/screens.ts");
  const screens = objectNamed(table, "SCREENS");
  const components = objectNamed(parsedOrExit(`${SRC}/App.tsx`, "src/App.tsx"), "COMPONENTS");
  if (screens === null || components === null) {
    console.error("step-budget: no SCREENS table or no COMPONENTS map, so no route can be resolved");
    process.exit(1);
  }
  const componentOf = new Map();
  for (const property of components.properties) {
    if (ts.isPropertyAssignment(property)) {
      componentOf.set(property.name.getText(), property.initializer.getText());
    }
  }
  const routes = new Map();
  for (const property of screens.properties) {
    if (!ts.isPropertyAssignment(property) || !ts.isObjectLiteralExpression(property.initializer)) {
      continue;
    }
    const path = property.initializer.properties.find(
      (field) => ts.isPropertyAssignment(field) && field.name.getText() === "path",
    );
    const component = componentOf.get(property.name.getText());
    if (path !== undefined && ts.isStringLiteral(path.initializer) && component !== undefined) {
      routes.set(path.initializer.text, component);
    }
  }
  return routes;
}

// The kiosk draws self-order alone, apart from the till's shell and its screen table (ADR-0224), so
// its route is named here, with the file that draws it.
const KIOSK = { path: "/kiosk", component: "KioskApp" };

/** The file under `src/` that draws `component`, without its extension. */
const fileOf = (component) => (component === KIOSK.component ? `components/${component}` : `screens/${component}`);

const routes = routeTable().set(KIOSK.path, KIOSK.component);
/** What the package draws on any screen, whatever the screen's own file imports. */
const registry = read(`${SRC}/package/registry.tsx`) ?? "";
const screenCache = new Map();

/** The tap actions of the screen `route` renders, or `null` with a reason if it cannot be resolved. */
function actionsForRoute(route) {
  if (screenCache.has(route)) {
    return screenCache.get(route);
  }
  const component = routes.get(route);
  if (component === undefined) {
    const resolved = { error: `no screen with path "${route}" in src/state/screens.ts` };
    screenCache.set(route, resolved);
    return resolved;
  }
  const file = `src/${fileOf(component)}.tsx`;
  const path = `${SRC}/${fileOf(component)}.tsx`;
  const text = read(path);
  const resolved =
    text === null
      ? { error: `route ${route} renders ${component}, but ${file} is missing` }
      : { ...tapActions(path, text), component };
  if (resolved.parseError !== undefined && resolved.parseError !== null) {
    screenCache.set(route, {
      error: `route ${route} renders ${component}, and ${file} does not parse (${resolved.parseError}) — fix the syntax; nothing on that screen can be resolved until it does`,
    });
    return screenCache.get(route);
  }
  screenCache.set(route, resolved);
  return resolved;
}

/** The tap actions and outcome marks of a part of the screen `route` renders (`step-scan.mjs`). */
function actionsForPart(route, part) {
  const screen = actionsForRoute(route);
  if (screen.error !== undefined) {
    return screen;
  }
  const screenText = read(`${SRC}/${fileOf(screen.component)}.tsx`) ?? "";
  return scanPart({ route, component: screen.component, screenText, registryText: registry, part, read: (path) => read(`${SRC}/${path}`) });
}

/** A declared place — a step, or an outcome — resolved in its screen, or in the part it names. */
function resolve({ route, part }) {
  return part === undefined ? actionsForRoute(route) : actionsForPart(route, part);
}

const failures = [];
for (const { task, budget, steps, outcome } of TASKS) {
  if (steps.length > budget) {
    failures.push(
      `"${task}" takes ${steps.length} taps but its budget is ${budget} — cut a step, or make the case for raising the budget in docs/ui-ux.md §6`,
    );
  }
  for (const [index, step] of steps.entries()) {
    const resolved = resolve(step);
    if (resolved.error !== undefined) {
      failures.push(`"${task}" step ${index + 1}: ${resolved.error}`);
      continue;
    }
    if (!resolved.actions.has(step.action)) {
      failures.push(
        `"${task}" step ${index + 1} claims a tap calling \`${step.action}\` on ${step.route} (${resolved.component}), and no interactive element there calls it — the flow changed, or the declaration is stale`,
      );
      continue;
    }
    // The element the browser harness will click has to be findable. Without this the two gates
    // drift apart: the analyser stays green on a flow the harness cannot walk, which is the
    // failure ADR-0109 exists to prevent.
    if (!resolved.marked.has(step.action)) {
      failures.push(
        `"${task}" step ${index + 1} calls \`${step.action}\` on ${step.route} (${resolved.component}), but no element there carries \`data-step="${step.action}"\` — add it to the element with that handler, or the browser step gate cannot find the tap`,
      );
    }
  }
  // A task with no stated outcome is a task the browser gate can only walk, not judge: it would
  // click the declared taps and assert nothing, which is the blind spot with extra steps.
  if (outcome === undefined) {
    failures.push(
      `"${task}" declares no outcome — say where the flow ends, as { route, mark }, or the replay proves only that the taps exist`,
    );
    continue;
  }
  const landing = resolve(outcome);
  if (landing.error !== undefined) {
    failures.push(`"${task}" outcome: ${landing.error}`);
    continue;
  }
  if (!landing.outcomes.has(outcome.mark)) {
    failures.push(
      `"${task}" ends at \`data-outcome="${outcome.mark}"\` on ${outcome.route} (${landing.component}), and no element there carries it — mark whatever appears once the flow has succeeded (an element in a component the screen imports is found once the outcome names that file as \`part\`), or the browser gate has nothing to wait for`,
    );
  }
}

if (failures.length > 0) {
  console.error("step-budget: FAILED");
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}

const taps = TASKS.reduce((total, { steps }) => total + steps.length, 0);
console.log(
  `step-budget: ok — ${TASKS.length} tasks, ${taps} taps, every one resolved to a real handler and inside its budget.`,
);
for (const { task, budget, steps } of TASKS) {
  const at = steps.length === budget ? " (at the ceiling)" : "";
  console.log(`  ${steps.length}/${budget} ${task}${at}`);
}
