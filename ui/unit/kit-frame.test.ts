// The till's frame primitives (`src/kit/`, ADR-0321 decisions 1 and 3): the frame's rows and its
// bound, a screen's pinned header and action bar beside its body, and a scroll region that keeps
// the item last changed in view.

import { afterEach, describe, expect, it, vi } from "vitest";
import { createSignal } from "solid-js";
import { render } from "solid-js/web";

import { ActionBar } from "../src/kit/ActionBar";
import { AppFrame } from "../src/kit/AppFrame";
import { Screen } from "../src/kit/Screen";
import { ScrollRegion } from "../src/kit/ScrollRegion";

let dispose: (() => void) | undefined;

afterEach(() => {
  dispose?.();
  dispose = undefined;
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

function draw(view: () => Node): HTMLElement {
  const target = document.createElement("div");
  document.body.append(target);
  dispose = render(() => view(), target);
  return target;
}

/** An element with `text`, for a slot. */
function node(tag: string, text: string, attributes: Record<string, string> = {}): HTMLElement {
  const element = document.createElement(tag);
  element.textContent = text;
  for (const [name, value] of Object.entries(attributes)) {
    element.setAttribute(name, value);
  }
  return element;
}

/** Holds the frame callbacks, so the test says when the frame comes. */
function holdFrames(): { run: () => void } {
  const frames: FrameRequestCallback[] = [];
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    frames.push(callback);
    return frames.length;
  });
  return { run: () => frames.splice(0).forEach((frame) => frame(0)) };
}

describe("the frame", () => {
  it("is bounded and does not scroll, with the status bar, the banners and the screen as its rows", () => {
    const target = draw(() => AppFrame({ status: node("header", "status"), banners: node("p", "banner"), children: node("main", "screen") }) as Node);
    const frame = target.querySelector<HTMLElement>("[data-frame]");
    expect(frame?.className).toContain("h-full");
    expect(frame?.className).toContain("overflow-hidden");
    // Too short to bound, a phone on its side: the page scrolls as before.
    expect(frame?.className).toContain("frame-short:overflow-visible");
    expect([...(frame?.children ?? [])].map((row) => row.textContent)).toEqual(["status", "banner", "screen"]);
    expect(frame?.inert === true || frame?.hasAttribute("inert") === true).toBe(false);
  });

  it("is inert while asked to be, as under the idle lock", () => {
    const target = draw(() => AppFrame({ status: node("header", ""), banners: null, inert: true, children: node("main", "") }) as Node);
    // Set as the `inert` property, which a browser reflects as the attribute; jsdom has no such property.
    const frame = target.querySelector<HTMLElement>("[data-frame]");
    expect(frame?.inert === true || frame?.hasAttribute("inert") === true).toBe(true);
  });
});

describe("a screen", () => {
  it("draws its header, its body and its action bar in that order, the bar outside the body", () => {
    const target = draw(
      () =>
        Screen({
          header: node("h1", "Table 4"),
          actions: ActionBar({ children: node("button", "Send") }) as HTMLElement,
          children: ScrollRegion({ children: node("ul", "lines") }) as HTMLElement,
        }) as Node,
    );
    const screen = target.querySelector<HTMLElement>("[data-screen]");
    expect([...(screen?.children ?? [])].map((row) => row.textContent)).toEqual(["Table 4", "lines", "Send"]);
    const region = target.querySelector("[data-scroll-region]");
    const bar = target.querySelector("[data-action-bar]");
    expect(region?.contains(bar ?? null)).toBe(false);
    expect(region?.className).toContain("overflow-y-auto");
    expect(region?.className).toContain("min-h-0");
  });

  it("draws no header row when it has none", () => {
    const target = draw(() => Screen({ children: ScrollRegion({ children: node("p", "body") }) as HTMLElement }) as Node);
    expect(target.querySelector("[data-screen]")?.children).toHaveLength(1);
  });

  it("takes placement classes on its scroll region and its action bar", () => {
    const target = draw(() => Screen({ actions: ActionBar({ class: "mt-4", children: null }) as HTMLElement, children: ScrollRegion({ class: "p-4", children: null }) as HTMLElement }) as Node);
    expect(target.querySelector("[data-scroll-region]")?.classList.contains("p-4")).toBe(true);
    expect(target.querySelector("[data-action-bar]")?.classList.contains("mt-4")).toBe(true);
  });
});

describe("a scroll region", () => {
  it("yields to the page on a frame too short to bound only when it is a screen's body", () => {
    const target = draw(() => [ScrollRegion({ body: true, children: null }), ScrollRegion({ children: null })] as unknown as Node);
    const [body, inner] = [...target.querySelectorAll("[data-scroll-region]")];
    expect(body?.classList.contains("frame-short:overflow-visible")).toBe(true);
    expect(inner?.classList.contains("frame-short:overflow-visible")).toBe(false);
    expect(inner?.classList.contains("overflow-y-auto")).toBe(true);
  });

  it("brings the item marked changed into view, by the least distance, each time it is told", () => {
    const frames = holdFrames();
    const [changed, setChanged] = createSignal<string | undefined>(undefined, { equals: false });
    const item = node("li", "Iced tea", { "data-changed": "" });
    const scrolled = vi.fn();
    item.scrollIntoView = scrolled;
    draw(() => ScrollRegion({ get changed() { return changed(); }, children: [node("li", "Margherita"), item] }) as Node);
    frames.run();
    expect(scrolled).not.toHaveBeenCalled();
    setChanged("line-2");
    frames.run();
    expect(scrolled).toHaveBeenCalledOnce();
    expect(scrolled).toHaveBeenCalledWith({ block: "nearest", inline: "nearest" });
    setChanged("line-2");
    frames.run();
    expect(scrolled).toHaveBeenCalledTimes(2);
  });

  it("brings it into view again when what it shows changes, and not while nothing is changed", () => {
    const frames = holdFrames();
    const [changed, setChanged] = createSignal<string | undefined>(undefined);
    const [open, setOpen] = createSignal(false);
    const item = node("li", "Iced tea", { "data-changed": "" });
    const scrolled = vi.fn();
    item.scrollIntoView = scrolled;
    draw(() => ScrollRegion({ get changed() { return changed(); }, get shown() { return open(); }, children: item }) as Node);
    setOpen(true);
    frames.run();
    expect(scrolled).not.toHaveBeenCalled();
    setChanged("line-1");
    frames.run();
    setOpen(false);
    frames.run();
    expect(scrolled).toHaveBeenCalledTimes(2);
  });
});
