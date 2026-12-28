// Channels & payments is gone (UI standard v2 step 4.9): every card it had is a Settings group, so its
// address opens the sales channels and payment methods group for the store in context, and the
// Settings area's "Cũng ở đây" no longer names it.

import { Route, Router } from "@solidjs/router";
import { cleanup, render, waitFor } from "@solidjs/testing-library";
import { afterEach, describe, expect, it } from "vitest";

import { ChannelsRedirect } from "../src/screens/settings-area/ChannelsRedirect";
import { screensOpenedFrom } from "../src/state/screens";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";

describe("the old Channels & payments address", () => {
  afterEach(cleanup);

  it("opens the sales channels and payment methods group", async () => {
    selectTenant(TENANT, "Demo Pizza Vietnam");
    selectStore(STORE, "Ginza");
    window.history.replaceState(null, "", `/t/${TENANT}/channels`);
    render(() => (
      <Router>
        <Route path="/t/:tenant/channels" component={ChannelsRedirect} />
        <Route path="*" component={() => <p>elsewhere</p>} />
      </Router>
    ));
    await waitFor(() => expect(window.location.pathname).toBe(`/t/${TENANT}/settings`));
    expect(window.location.search).toContain("node=channels");
  });

  it("is not listed again under the Settings area", () => {
    expect(screensOpenedFrom("settingsArea")).not.toContain("channels");
  });
});
