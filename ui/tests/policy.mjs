// Watches a page for what the edge's content security policy refuses.
//
// The edge lets a till page load, run and connect to nothing but itself (ADR-0198 decision 1 and
// `crates/pos-edge/src/http/assets.rs`). Chromium reports each refusal on the console; any one fails the
// test, so a flow that quietly lost its socket, a style or the rules module cannot pass.

import { expect } from "@playwright/test";

/** Starts watching `page`, and returns the check to make once the test is done with it. */
export function watchPolicy(page) {
  const refused = [];
  page.on("console", (message) => {
    if (message.text().includes("Content Security Policy")) refused.push(message.text());
  });
  return () => expect(refused, "what the till's content security policy refused").toEqual([]);
}
