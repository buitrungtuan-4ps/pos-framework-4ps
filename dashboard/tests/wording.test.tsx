// The Languages & wording screen, written by `cargo xtask new screen --app dashboard`: it draws its title.
// Test what the screen does here as it grows.

import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it } from "vitest";

import { t } from "../src/i18n";
import { Wording } from "../src/screens/Wording";

afterEach(cleanup);

describe("Wording", () => {
  it("draws its title", () => {
    render(() => <Wording />);
    expect(screen.getByRole("heading", { name: t("nav.wording") })).toBeTruthy();
  });
});
