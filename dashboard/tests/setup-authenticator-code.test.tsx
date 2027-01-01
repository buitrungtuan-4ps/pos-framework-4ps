// The first administrator's authenticator key is shown as a code to scan and as text, and goes nowhere else.

import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { Route, Router } from "@solidjs/router";
import { afterEach, describe, expect, it, vi } from "vitest";

const { setup } = vi.hoisted(() => ({ setup: vi.fn() }));
vi.mock("../src/api/client", async (original) => ({
  ...(await original<typeof import("../src/api/client")>()),
  api: { setup },
}));

import { modulePath } from "../src/screens/floor/QrSheet";
import { Setup } from "../src/screens/Setup";

afterEach(cleanup);

describe("enrolling the first administrator", () => {
  it("draws the whole otpauth address as a code, beside the secret to type", async () => {
    // Made up: it opens nothing.
    const secret = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP";
    const uri = `otpauth://totp/POS:owner?secret=${secret}&issuer=POS&algorithm=SHA1&digits=6&period=30`;
    setup.mockResolvedValue({ otpauth_uri: uri, secret_base32: secret });
    const asked = vi.spyOn(globalThis, "fetch");
    const { container } = render(() => (
      <Router>
        <Route path="*" component={Setup} />
      </Router>
    ));
    fireEvent.submit(container.querySelector("form") as HTMLFormElement);

    const code = await screen.findByRole("img", { name: "QR code for your authenticator app" });
    const { default: qrcode } = await import("qrcode-generator");
    const expected = qrcode(0, "M");
    expected.addData(uri);
    expected.make();
    const size = expected.getModuleCount();
    const grid = Array.from({ length: size }, (_, row) => Array.from({ length: size }, (_, col) => expected.isDark(row, col)));
    expect(code.querySelector("path")?.getAttribute("d")).toBe(modulePath(grid));
    expect(code.getAttribute("viewBox")).toBe(`0 0 ${size + 8} ${size + 8}`);
    expect(screen.getByText(secret)).toBeTruthy();
    expect(screen.getByText(uri)).toBeTruthy();
    // Nothing is asked of any service to draw it, and the page's own address does not hold it.
    expect(asked).not.toHaveBeenCalled();
    expect(window.location.href).not.toContain(secret);
  });
});
