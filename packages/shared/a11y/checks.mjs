// What every front end's browser suite asks of a screen as drawn (ADR-0383): axe-core's WCAG rules,
// and the two faults axe-core does not name, checked here.
//
// Nothing in `packages/shared` imports a package, so the caller hands in axe-core's own script as text.
// Used by `ui/tests/axe.spec.mjs` (the till, the kiosk and the guest page) and by the console's replay.

/** WCAG 2.0, 2.1 and 2.2, A and AA. No best-practice rule: those are advice (decision 2). */
const TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];

/**
 * Rules set by name, each with its reason. axe-core calls `label-content-name-mismatch` experimental,
 * so it is asked for by name: a version that stops running it with its tag must not drop it unseen.
 */
const RULES = { "label-content-name-mismatch": { enabled: true } };

/** Readies `page`, before it opens anything, for {@link faults}: elements remember a click listener. */
export async function watchClicks(page) {
  await page.addInitScript(() => {
    const listening = new WeakSet();
    window.__listensForClicks = (element) => listening.has(element);
    const add = EventTarget.prototype.addEventListener;
    EventTarget.prototype.addEventListener = function (type, ...rest) {
      if (type === "click" && this instanceof Element) listening.add(this);
      return add.call(this, type, ...rest);
    };
  });
}

/** In the page: scroll areas no keyboard reaches, and elements that act on a click and are no control. */
function ownFaults() {
  const named = (element) => {
    const mark = ["data-outcome", "data-step"].find((name) => element.hasAttribute(name));
    if (element.id !== "") return `#${element.id}`;
    if (mark !== undefined) return `[${mark}="${element.getAttribute(mark)}"]`;
    return `${element.tagName.toLowerCase()}.${element.getAttribute("class") ?? ""} "${(element.textContent ?? "").trim().slice(0, 40)}"`;
  };
  const drawn = (element) => element.checkVisibility({ visibilityProperty: true });
  const reached = (element) => element.tabIndex >= 0 && !element.matches(":disabled") && drawn(element);
  const scrolls = (element) => {
    const { overflowX, overflowY } = getComputedStyle(element);
    const asked = (value) => value === "auto" || value === "scroll";
    return (
      (asked(overflowY) && element.scrollHeight > element.clientHeight + 1) ||
      (asked(overflowX) && element.scrollWidth > element.clientWidth + 1)
    );
  };
  // A dialog's click closes it from its backdrop, which Escape does as well.
  const control = "a[href], button, input, select, textarea, label, summary, option, dialog, [role][tabindex]";
  const found = [];
  // The page itself scrolls with the arrow keys, so only what is inside it is asked about.
  for (const element of document.body.querySelectorAll("*")) {
    if (!drawn(element)) continue;
    if (scrolls(element) && !reached(element) && ![...element.querySelectorAll("*")].some(reached)) {
      found.push({ rule: "scroll-area-out-of-reach", target: named(element) });
    }
    // `$$click` is where Solid keeps the handler of an `onClick`, which it listens for on the document.
    const acts = element.$$click !== undefined || element.onclick != null || window.__listensForClicks(element);
    if (acts && !element.matches(control)) {
      found.push({ rule: "click-on-no-control", target: named(element) });
    }
  }
  return found;
}

/**
 * The faults on `page` as it is drawn now, each `{ rule, target }`. `contrastOnly` is for the second
 * theme, where nothing but colour differs (decision 3).
 */
export async function faults(page, axeSource, { contrastOnly = false } = {}) {
  if (!(await page.evaluate(() => "axe" in window))) await page.evaluate(axeSource);
  const options = contrastOnly
    ? { runOnly: { type: "rule", values: ["color-contrast"] } }
    : { runOnly: { type: "tag", values: TAGS }, rules: RULES };
  const violations = await page.evaluate(
    async (asked) => (await window.axe.run(document, { ...asked, resultTypes: ["violations"] })).violations,
    options,
  );
  const named = violations.flatMap(({ id, nodes }) => nodes.map(({ target }) => ({ rule: id, target: target.join(" ") })));
  return contrastOnly ? named : [...named, ...(await page.evaluate(ownFaults))];
}

/**
 * Draws `page` in a theme, and waits until no colour is halfway through a transition. A page that set
 * its own (`data-theme`, as a kitchen's screens do) is set to this one, or it would be seen in one only.
 */
async function drawnIn(page, colorScheme) {
  await page.emulateMedia({ colorScheme });
  await page.evaluate(async (theme) => {
    const { dataset } = document.documentElement;
    if (dataset.theme !== undefined) dataset.theme = theme;
    const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
    const moving = () => document.getAnimations().some(({ effect }) => effect?.getComputedTiming().endTime !== Infinity);
    // Two still frames, not one: a colour an element inherits starts to change when its parent's is done.
    for (let still = 0; still < 2; still = moving() ? 0 : still + 1) await frame();
  }, colorScheme);
}

/**
 * Checks the screen now drawn: every rule in the light theme, contrast alone in the dark one. The theme it
 * is already in goes first, so a walk changes theme once a screen. Each fault is a line naming the screen,
 * so a walk can list them all at its end.
 */
export async function screenFaults(page, axeSource, screen) {
  const dark = await page.evaluate(() => matchMedia("(prefers-color-scheme: dark)").matches);
  const lines = [];
  for (const theme of dark ? ["dark", "light"] : ["light", "dark"]) {
    await drawnIn(page, theme);
    const found = await faults(page, axeSource, { contrastOnly: theme === "dark" });
    lines.push(...found.map(({ rule, target }) => `${screen} (${theme}): ${rule} at ${target}`));
  }
  return lines;
}
