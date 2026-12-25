// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

// The language bar (ADR-0324 decision 1), each language named in itself; it repaints only when the
// menu's languages, or the one it is in, changed.

import { get, watch } from "./store.js";
import { el, languageName, paint } from "./ui.js";

export function mountLanguages(region, load) {
  let drawn = null;
  watch(["menu", "view"], () => {
    const menu = get("menu");
    region.hidden = !menu || get("view") === "sent";
    const shown = menu ? JSON.stringify([menu.languages, menu.language]) : null;
    if (region.hidden || shown === drawn) return;
    drawn = shown;
    // `en-US` asked, `en` offered: that button is the pressed one.
    paint(region, menu.languages.map((language) => el("button", {
      text: languageName(language),
      lang: language,
      focusKey: `lang:${language}`,
      "aria-pressed": String(language === menu.language.split("-")[0] || language === menu.language),
      onClick: () => load(language),
    })));
  });
}
