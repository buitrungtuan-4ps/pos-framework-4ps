// What a control says it is: a name that holds the words drawn on it (WCAG 2.5.3), and a region the
// keyboard can stop on where it may hold nothing else to stop on (WCAG 2.1.1).

import { afterEach, expect, it } from "vitest";
import { createComponent, render } from "solid-js/web";

import { DeviceMenuButton, DeviceMenuPanel } from "../src/components/DeviceMenu";
import { ScrollRegion } from "../src/kit/ScrollRegion";

afterEach(() => document.body.replaceChildren());

it("the language button's name holds the language written on it", () => {
  const disposers = [render(DeviceMenuButton, document.body), render(DeviceMenuPanel, document.body)];
  const menu = document.querySelector<HTMLButtonElement>('[data-outcome="device-menu-button"]');
  menu?.click();
  const button = document.querySelector('[data-outcome="language-button"]');
  expect(button?.textContent).toBe("Tiếng Việt");
  expect(button?.getAttribute("aria-label")).toBe("Language: Tiếng Việt");
  menu?.click();
  disposers.forEach((dispose) => dispose());
});

it("a scroll region is a stop for the keyboard only where it is asked to be", () => {
  const dispose = render(
    () => [createComponent(ScrollRegion, { focusable: true, children: "figures" }), createComponent(ScrollRegion, { children: "lines" })],
    document.body,
  );
  const stops = [...document.querySelectorAll("[data-scroll-region]")].map((region) => region.getAttribute("tabindex"));
  expect(stops).toEqual(["0", null]);
  dispose();
});
