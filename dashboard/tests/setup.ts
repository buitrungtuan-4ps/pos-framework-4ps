// Holds every catalogue before any test runs. The console fetches a language's catalogue when it is
// first wanted (`src/i18n/index.ts`), so `setLocale("vi")` in a browser that has not fetched it yet
// switches a moment later; a test that switches and then reads Vietnamese at once wants the switch
// the page makes once the catalogue is held. `tests/i18n-lazy.test.ts` tests the fetch itself.

import { beforeEach } from "vitest";

import { LOCALES, loadCatalogue } from "../src/i18n";
import { forgetStores } from "../src/lib/registry";

// One test's stores are not the next one's.
beforeEach(forgetStores);

await Promise.all(LOCALES.map((code) => loadCatalogue(code)));
