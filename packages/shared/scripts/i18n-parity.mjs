// The locale-parity gate (ADR-0020, roadmap v3 Q2).
//
// Every locale catalogue must carry exactly the key set `en.json` carries. `en` is the enforced
// floor: `MessageKey = keyof typeof en` in `src/i18n/index.ts`, and `t()` falls back to the English
// message for any key a translation is missing.
//
// # What this checks that nothing else does
//
// Precisely one property, and it is worth being exact about the scope so nobody over-trusts this
// script. A *bad* key is already impossible: `t()` takes `MessageKey`, so a typo'd or absent key is
// a type error and `tsc --noEmit` — which runs ahead of this in `pnpm build` — rejects it.
//
// What the type system cannot see is the other catalogues. A key added to `en.json` and forgotten in
// `vi.json` type-checks perfectly and *works*: the runtime falls back to English. So it ships, and a
// Vietnamese operator gets an English string in the middle of a shift, with nothing failing anywhere
// to say so. The fallback is the right runtime behaviour — a blank or a raw key on a till would be
// worse — which is exactly why it needs a build-time check instead: the safety net is silent.
//
// The reverse direction matters too, if less urgently: a key in `vi.json` that `en.json` has dropped
// is dead weight and usually the leftover half of a rename.
//
// It also holds the messages to what the code asks for: one that nothing names is translated three
// times and offered on the wording screen, where changing it does nothing.
//
// Run by `pnpm i18n:parity`, which `pnpm build` invokes.

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

// Shared by `ui/` and `dashboard/` from `packages/shared/`, and run from the front end's own root.
const I18N = join(process.cwd(), "src", "i18n");
const FLOOR = "en";

function catalogue(locale) {
  const parsed = JSON.parse(readFileSync(join(I18N, `${locale}.json`), "utf8"));
  // The catalogues are flat: keys are dotted strings, not nested objects, because `MessageKey` is
  // `keyof typeof en` and a nested shape would type only the top level. Guard the assumption rather
  // than silently comparing the wrong thing if someone nests one later.
  const nested = Object.entries(parsed)
    .filter(([, value]) => typeof value !== "string")
    .map(([key]) => key);
  if (nested.length > 0) {
    console.error(
      `i18n-parity: ${locale}.json has non-string values (${nested.slice(0, 5).join(", ")}).\n` +
        "  The catalogues are flat by design — dotted keys, string values — because MessageKey is\n" +
        "  `keyof typeof en`. Flatten it, or this gate and the key type are both comparing the wrong\n" +
        "  thing.",
    );
    process.exit(1);
  }
  return new Set(Object.keys(parsed));
}

const locales = readdirSync(I18N)
  .filter((name) => name.endsWith(".json"))
  .map((name) => name.slice(0, -".json".length))
  .sort();

if (!locales.includes(FLOOR)) {
  console.error(`i18n-parity: no ${FLOOR}.json, and ${FLOOR} is the floor every locale is compared to.`);
  process.exit(1);
}

const floor = catalogue(FLOOR);
let failed = false;

for (const locale of locales) {
  if (locale === FLOOR) continue;
  const keys = catalogue(locale);
  const missing = [...floor].filter((key) => !keys.has(key)).sort();
  const extra = [...keys].filter((key) => !floor.has(key)).sort();

  if (missing.length > 0) {
    failed = true;
    console.error(
      `i18n-parity: ${locale}.json is missing ${missing.length} key(s) that ${FLOOR}.json has.\n` +
        "  These render in English at runtime rather than failing, so nothing else catches them:",
    );
    for (const key of missing.slice(0, 20)) console.error(`    - ${key}`);
    if (missing.length > 20) console.error(`    … and ${missing.length - 20} more`);
  }

  if (extra.length > 0) {
    failed = true;
    console.error(
      `i18n-parity: ${locale}.json has ${extra.length} key(s) ${FLOOR}.json does not.\n` +
        `  Unreachable — ${FLOOR} is the key list — so this is dead weight or half a rename:`,
    );
    for (const key of extra.slice(0, 20)) console.error(`    - ${key}`);
    if (extra.length > 20) console.error(`    … and ${extra.length - 20} more`);
  }
}

// English is the one language here whose nouns change with a count, so a count beside a bare plural
// reads "1 bills". Vietnamese and Japanese need no other form. The check knows a count by its name,
// `{count}`, and by the "(s)" a sentence uses to avoid the question.
const BARE_COUNT = /\{count(?:, number)?\} (?:[a-z]+ )?[a-z]+s\b|[a-z]\(s\)/;
const english = JSON.parse(readFileSync(join(I18N, `${FLOOR}.json`), "utf8"));
const bare = Object.keys(english).filter((key) => BARE_COUNT.test(english[key]));
if (bare.length > 0) {
  failed = true;
  console.error(
    `i18n-parity: ${bare.length} English message(s) hold a count and no singular.\n` +
      "  Write {count, plural, one {# bill} other {# bills}}:",
  );
  for (const key of bare) console.error(`    - ${key}: ${english[key].slice(0, 80)}`);
}

// A key is used when the source holds it whole outside a comment, or builds it: a template that starts
// with a prefix of it. The server builds the rest, by these prefixes.
const BUILT_BY_THE_SERVER = [
  "people.standardRole.", // crates/pos-cloud/src/standard_roles.rs
  "people.startingRole.", // crates/pos-cloud/src/starting_roles.rs
  "provider.", // the label keys of an adapter's fields, in the provider registry
];

function sourceText(dir) {
  return readdirSync(dir, { withFileTypes: true })
    .filter((entry) => entry.name !== "generated")
    .map((entry) => {
      const path = join(dir, entry.name);
      if (entry.isDirectory()) return sourceText(path);
      return /\.(ts|tsx|js)$/.test(entry.name) ? readFileSync(path, "utf8") : "";
    })
    .join("\n");
}

const source = [join(process.cwd(), "src"), join(process.cwd(), "..", "packages", "shared")]
  .map(sourceText)
  .join("\n")
  .replace(/^\s*(?:\/\*[\s\S]*?\*\/|\/\/.*$)/gm, "");
const named = new Set(source.match(/[A-Za-z0-9_.]+/g));
const built = [...source.matchAll(/[`"']([A-Za-z0-9_]+(?:\.[A-Za-z0-9_]+)*\.)(?:\$\{|["']\s*\+)/g)].map((match) => match[1]);
const prefixes = [...new Set([...built, ...BUILT_BY_THE_SERVER])];
const unused = [...floor].filter((key) => !named.has(key) && !prefixes.some((prefix) => key.startsWith(prefix)));
if (unused.length > 0) {
  failed = true;
  console.error(
    `i18n-parity: ${unused.length} message(s) nothing uses.\n` +
      "  Delete them from every catalogue. One the server names belongs in BUILT_BY_THE_SERVER:",
  );
  for (const key of unused) console.error(`    - ${key}`);
}

if (failed) process.exit(1);

const others = locales.filter((locale) => locale !== FLOOR);
console.log(
  `i18n-parity: ok — ${floor.size} keys, and ${others.join(", ") || "no other locale"} ` +
    `match ${FLOOR} exactly.`,
);
