// The source scanner behind the step budget (`step-budget.mjs`, ADR-0109): what one file of the till
// says about its taps and its outcome marks, and which component files count as part of a screen.
//
// Kept apart from `step-budget.mjs` so it can be tested (`unit/step-scan.test.ts`) without running the
// gate over the real tree, which exits the process. It reads no file itself: the caller passes text,
// or a `read` that answers for a path under `src/`.

import ts from "typescript";

/** A TSX syntax tree of `text`, kept with its parse diagnostics. */
export function parse(path, text) {
  return ts.createSourceFile(path, text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
}

/**
 * The first parse error in a source file, or `null`.
 *
 * A file that does not parse yields an empty tree, so every lookup against it comes back "nothing
 * here" and the failure reads as a missing attribute rather than as broken syntax. Naming the real
 * cause costs one line and saves the wrong bug being chased — this script hit it on its own change.
 */
export function parseError(source) {
  const [first] = source.parseDiagnostics ?? [];
  if (first === undefined) {
    return null;
  }
  return ts.flattenDiagnosticMessageText(first.messageText, " ");
}
/**
 * Every identifier called inside an interactive handler in one source file (a screen or a part of
 * one), the actions whose element carries a matching `data-step`, and every `data-outcome` mark.
 *
 * Deliberately the *called* identifiers rather than the handler expression's text: a tap is written
 * as `onClick={() => void guard(() => fire(id))}`, and what the operator is doing is `fire` — the
 * wrapper is error plumbing. Collecting call targets sees through any depth of wrapper.
 */
export function tapActions(path, text) {
  const source = parse(path, text);
  const broken = parseError(source);
  if (broken !== null) {
    return { actions: new Set(), marked: new Set(), outcomes: new Set(), parseError: broken };
  }
  const handlers = new Set(["onClick", "onSubmit", "onChange"]);
  // A kit component with two taps on one tag (`Stepper`'s `−` and `+`) names each tap's handler and
  // its mark as a pair, and each pair is held to the same rule as `data-step` and its handler.
  const paired = new Map([
    ["onDecrease", "decreaseStep"],
    ["onIncrease", "increaseStep"],
    // A kit `RowMenu`'s `⋯`, which opens the row's rare acts.
    ["onOpenChange", "openStep"],
  ]);
  const actions = new Set();
  const marked = new Set();
  const outcomes = new Set();
  const collectCalls = (node, into) => {
    if (ts.isCallExpression(node)) {
      const target = node.expression;
      if (ts.isIdentifier(target)) {
        into.add(target.text);
      } else if (ts.isPropertyAccessExpression(target)) {
        into.add(target.name.text);
      }
    }
    ts.forEachChild(node, (child) => collectCalls(child, into));
  };
  // The `step` of each mode written into a kit `SegmentedControl`'s `segments`, which the kit puts on
  // that mode's button as its `data-step`: one element in the source, a button per mode on screen.
  const collectSegmentSteps = (node, into) => {
    if (
      ts.isPropertyAssignment(node) &&
      ts.isIdentifier(node.name) &&
      node.name.text === "step" &&
      ts.isStringLiteral(node.initializer)
    ) {
      into.push(node.initializer.text);
    }
    ts.forEachChild(node, (child) => collectSegmentSteps(child, into));
  };
  // Per *element*, not per file: the `data-step` and the handler have to be on the same tag, or the
  // attribute could name an action some other button on the screen happens to call
  // ([ADR-0109](../../docs/adr/0109-counting-the-taps-an-operator-makes.md)).
  const visitElement = (attributes) => {
    const called = new Set();
    const steps = [];
    const pairCalls = new Map();
    const pairSteps = new Map();
    for (const attribute of attributes.properties) {
      if (!ts.isJsxAttribute(attribute) || attribute.initializer === undefined) {
        continue;
      }
      const name = attribute.name.getText();
      if (handlers.has(name)) {
        collectCalls(attribute.initializer, called);
      }
      if (name === "data-step" && ts.isStringLiteral(attribute.initializer)) {
        steps.push(attribute.initializer.text);
      }
      if (paired.has(name)) {
        const into = new Set();
        collectCalls(attribute.initializer, into);
        pairCalls.set(paired.get(name), into);
      }
      if ([...paired.values()].includes(name) && ts.isStringLiteral(attribute.initializer)) {
        pairSteps.set(name, attribute.initializer.text);
      }
      if (name === "segments") {
        collectSegmentSteps(attribute.initializer, steps);
      }
      // An outcome mark carries no handler and needs none: it names a thing that becomes visible
      // when a flow has succeeded, which is what the browser gate waits on. Collected per file
      // rather than per element, because nothing about it has to sit on the tap.
      if (name === "data-outcome" && ts.isStringLiteral(attribute.initializer)) {
        outcomes.add(attribute.initializer.text);
      }
    }
    for (const action of called) {
      actions.add(action);
    }
    // The attribute counts only when the element it sits on really calls what it names. That is the
    // half of the lock the browser harness cannot check for itself. A segment's step is held to the
    // same rule: the control's own `onChange` must call it.
    for (const step of steps) {
      if (called.has(step)) {
        marked.add(step);
      }
    }
    for (const [stepName, into] of pairCalls) {
      for (const action of into) {
        actions.add(action);
      }
      const pairStep = pairSteps.get(stepName);
      if (pairStep !== undefined && into.has(pairStep)) {
        marked.add(pairStep);
      }
    }
  };
  const walk = (node) => {
    if (ts.isJsxSelfClosingElement(node) || ts.isJsxOpeningElement(node)) {
      visitElement(node.attributes);
    }
    ts.forEachChild(node, walk);
  };
  walk(source);
  return { actions, marked, outcomes };
}

/**
 * What a part of a screen says: a component file under `src/` that the screen imports, such as the
 * option sheet the order screen opens. The import is required, so a part cannot name a file the
 * screen no longer draws. Taps and outcome marks are found in a part the same way, so an element
 * moved out of a screen file keeps its `data-step` or `data-outcome` counted where it now lives.
 * A component the package draws on the screen is imported by the package's registry instead
 * (`src/package/registry.tsx`), which counts the same.
 *
 * @param {object} at
 * @param {string} at.route       the route the screen is drawn at, for messages
 * @param {string} at.component   the screen's component name
 * @param {string} at.screenText  the screen file's source
 * @param {string} [at.registryText]  the package registry's source
 * @param {string} at.part        the part's path under `src/`, e.g. `components/OptionSheet.tsx`
 * @param {(path: string) => string | null} at.read  a file's text under `src/`, or `null`
 */
export function scanPart({ route, component, screenText, registryText = "", part, read }) {
  const module = part.replace(/\.tsx$/, "");
  if (![screenText, registryText].some((source) => source.includes(`"../${module}"`))) {
    return { error: `route ${route} (${component}) does not import ${part}, so it is not part of that screen` };
  }
  const text = read(part);
  if (text === null) {
    return { error: `part ${part} of route ${route} is missing` };
  }
  const scanned = tapActions(part, text);
  if (scanned.parseError !== undefined) {
    return { error: `part ${part} of route ${route} does not parse (${scanned.parseError}) — fix the syntax; nothing in it can be resolved until it does` };
  }
  return { ...scanned, component: `${component} › ${part}` };
}
