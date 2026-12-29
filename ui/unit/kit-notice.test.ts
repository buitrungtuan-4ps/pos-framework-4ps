// The kit's `Notice` (`src/kit/Notice.tsx`): drawn only while there is something to say, and read out.

import { expect, it } from "vitest";
import { createSignal } from "solid-js";
import { createComponent, render } from "solid-js/web";

import { Notice } from "../src/kit/Notice";

it("is drawn while there is a message, said at once, and gone with it", () => {
  const [message, setMessage] = createSignal<string | null>(null);
  const target = document.createElement("div");
  const dispose = render(
    () =>
      createComponent(Notice, {
        get message() {
          return message();
        },
        "data-outcome": "refused",
      }),
    target,
  );
  expect(target.childElementCount).toBe(0);
  setMessage("The table is taken.");
  const drawn = target.querySelector('[data-outcome="refused"]');
  expect(drawn?.textContent).toBe("The table is taken.");
  expect(drawn?.getAttribute("role")).toBe("alert");
  setMessage(null);
  expect(target.childElementCount).toBe(0);
  dispose();
});

it("waits its turn where it states what already was", () => {
  const target = document.createElement("div");
  const dispose = render(() => createComponent(Notice, { message: "The clock is off.", role: "status" }), target);
  expect(target.firstElementChild?.getAttribute("role")).toBe("status");
  dispose();
});
