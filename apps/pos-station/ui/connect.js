// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

// The connect page: an edge address (or a pasted pairing link) and a six-digit code, handed to the
// app's `pair` command. On success the app opens the till already paired and closes this window, so
// there is no success state to draw here. Every refusal arrives as a key into `i18n.js`.
//
// On a store that asks for HTTPS, `pair` (or, at start, `connect_context`) answers the trust step
// instead (ADR-0281): the fingerprint the app computed from the store's root, for the person to
// compare with POS Console → Devices, and whether HTTP is still allowed. `trust_store` settles it.

"use strict";

(function () {
  applyStrings(document);
  reportLanguage();

  const form = document.getElementById("form");
  const address = document.getElementById("address");
  const code = document.getElementById("code");
  const submit = document.getElementById("submit");
  const error = document.getElementById("error");
  const notice = document.getElementById("notice");

  const show = (element, text) => {
    element.textContent = text;
    element.hidden = text === "";
  };

  const trust = document.getElementById("trust");
  const trustError = document.getElementById("trust-error");
  const accept = document.getElementById("trust-accept");
  const later = document.getElementById("trust-later");

  const offerTrust = (offer) => {
    form.hidden = true;
    trust.hidden = false;
    document.getElementById("fingerprint").textContent = offer.fingerprint;
    document.getElementById("trust-required").hidden = !offer.required;
    later.hidden = offer.required;
    accept.focus();
  };

  const settle = async (yes) => {
    show(trustError, "");
    accept.disabled = later.disabled = true;
    try {
      await invoke("trust_store", { accept: yes });
    } catch (refusal) {
      show(trustError, t(refusal && typeof refusal.key === "string" ? refusal.key : "error.unexpected"));
      accept.disabled = later.disabled = false;
    }
  };
  accept.addEventListener("click", () => void settle(true));
  later.addEventListener("click", () => void settle(false));

  invoke("connect_context")
    .then((context) => {
      if (context.address && address.value === "") {
        address.value = context.address;
      }
      if (context.notice) {
        show(notice, t(context.notice));
      }
      if (context.offer) {
        offerTrust(context.offer);
      }
    })
    .catch(() => {})
    .finally(() => (address.value === "" ? address : code).focus());

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    show(error, "");
    submit.disabled = true;
    submit.textContent = t("connect.working");
    try {
      const offer = await invoke("pair", { address: address.value, code: code.value });
      if (offer) {
        offerTrust(offer);
      }
    } catch (refusal) {
      const key = refusal && typeof refusal.key === "string" ? refusal.key : "error.unexpected";
      const seconds = refusal ? refusal.retry_after_seconds : undefined;
      if (key === "connect.error.too_many" && seconds === undefined) {
        show(error, t("connect.error.too_many_later"));
      } else {
        show(error, t(key, { seconds }));
      }
      submit.disabled = false;
      submit.textContent = t("connect.submit");
    }
  });
})();
