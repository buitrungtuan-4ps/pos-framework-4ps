# ADR-0323 — Settings are authored, then published

**Status** Accepted 2026-12-25 under the owner's approval of the UI standard proposal v2 (decision
D-13, option B: "an edit saves the authored value on the server; one «Xem & áp dụng» publishes");
superseded in part by [ADR-0338](0338-making-one-setting-live-takes-five-clicks-the-fifth-is-the-review.md)
(decision 5's click rule: making one setting live takes 5 clicks, the fifth the review) and by
[ADR-0342](0342-turning-a-capability-off-takes-five-clicks-from-the-features-group.md) (decision 8's
no-rise rule, for turning a capability off: 5 clicks from the Features group) ·
**Owner** @maintainers-architecture · **Date** 2026-12-25 · Amends
[ADR-0262](0262-hq-applies-pending-changes-once-for-a-scope-and-opens-a-store-by-a-checklist.md)
decision 1 · Extends ADR-0262 decision 4 · Builds on
[ADR-0246](0246-a-setting-has-one-source-and-publish-and-rollback-take-a-scope.md) and
[ADR-0318](0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md) · Relates to
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0169](0169-a-setting-value-can-require-a-recorded-confirmation.md)

## Context

ADR-0262 gave the console one pending bar and one «Xem & áp dụng». It counts a `(node, store)` pair
as pending when `POST /admin/config/preview` answers `unchanged: false`. That works for the menu, tax
and fees, which are saved first and published later. It does not work for register settings.
`PUT /admin/settings` and `DELETE /admin/settings` write the value **and** republish every store it
reaches in the same request (`publish_settings_to`). A register setting is therefore never pending,
and the bar never counts it. The Shared settings screen keeps 68 buttons that each publish, and the
settings are spread over several screens, each with its own way of choosing a scope.

ADR-0246 decision 1 already makes the authored value the only source: every settings publish
compiles a store's settings from the authored values. Saving a value without publishing it needs
no new store, only a write that stops before the publish.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep write-and-publish; add an index and search only | 68 publish buttons stay; settings never show as pending |
| B | **Save the authored value on the server (`publish: false`); one «Xem & áp dụng» publishes** | Amends ADR-0262 decision 1; a saved value that is not live must be marked; one publish carries everyone's pending values at its scope |
| C | Hold edits in the browser until applied | Lost on reload, invisible to a second admin, no concurrency check |
| D | A changeset resource with its own table (ADR-0262 option 1) | A second way for a config version to be born, which ADR-0125 and ADR-0262 rejected |

**B.**

## Decision

1. **`publish: false`.** `PUT /admin/settings` takes an optional `publish` (default `true`), and
   `DELETE /admin/settings` takes it as a query parameter. With `false` the request writes or clears
   the authored value and records the revision (ADR-0246 decision 4), but publishes nothing. It
   runs every check a write runs today: register, scope, value, country law, package lock, dropped
   tokens, permissions. Each store the value reaches is answered with the new token
   `SETTING_PUBLISH_HELD` ("saved, not published"). Older clients do not send the field, so they
   behave as before. The OpenAPI document and the console's types are regenerated. No permission is
   added: saving needs what writing needs today (`console.config.publish`, plus any permission the
   setting declares).
2. **Pending is derived, as ADR-0262 decision 1 derives it.** `POST /admin/config/preview` gains the
   node `settings`. It compiles one store's resolved settings through the same function
   `POST /admin/settings/publish` calls for that store, so the preview cannot drift from the
   publish. A saved value that differs from what a store runs makes the pair `(settings, store)`
   pending. Pending changes therefore live on the server: they survive a reload, a second admin sees
   them, and they carry the preview's existing concurrency check. The node joins the registry that
   the preview and a group's batch publish share, so that registry has 14 nodes, not 13.
3. **Applying at a scope carries every pending change there.** A settings publish always compiles
   every authored value (ADR-0246 decision 1). Applying `(settings, store)` therefore makes live
   every value saved for that store, whoever saved it. «Xem & áp dụng» lists every pending setting
   at the scope, old → new, with **who saved it and when**, read from the revision history. It also
   says that applying carries all of them. The pair is applied with
   `POST /admin/settings/publish` for each store, inside ADR-0262 decision 2's order (with "the
   rest", after `locale` and `store_profile`) and with its partial results (decision 3). The apply is
   audited against the person who pressed it. Other publishes also compile a store's settings and
   carry its pending values the same way: a write with `publish: true` from an old screen, a preset,
   a country seed, a rollback (ADR-0246 decision 2), and a locale publish that changes the country
   (ADR-0318 decision 4). Each says so in its own confirmation when the scope has pending values.
4. **A value that needs a recorded confirmation is confirmed when it is saved.** ADR-0169's notice
   is still asked at the save (`notice_confirmed`), not at apply. Once a value is saved, any publish
   at that scope can make it live (decision 3), so asking only at apply would let it go live
   unconfirmed through another publish. The review shows the notice beside the row with the name of
   the person who confirmed it.
5. **One Settings area.** The console gets one Settings area:
   - `/settings`: an index of groups, derived from key prefixes, with non-default and pending counts
     and search;
   - `/settings/<group>`: one group;
   - `/settings/history`: one history (ADR-0246), with a by-version view;
   - `/settings/advanced`: the raw tree editor, behind its existing permission.

   It has **one scope picker**, ADR-0262 decision 4's, now extended with **Country** (ADR-0318).
   The picker's levels are derived from each setting's `scopes`. A level a setting cannot hold is
   shown disabled with the reason. No screen in the area has its own scope card. There is one
   «Xem & áp dụng». Edits in the area are saved with `publish: false`, and the area has no
   per-setting publish button. Each changed row shows "đã lưu, chưa áp dụng", old → new, where the
   value comes from, and a one-tap revert. The review offers "Apply this change" on a single row,
   so making one change live costs no more clicks than today. The console step gate records that
   count before and after, and it may not rise.
6. **Guards.**
   - **Leaving with staged edits.** Saved values are not lost on leave. The bar says how many are
     pending at which scope, and leaving the area says so once. A form-driven node (decision 7)
     keeps ADR-0262's leave confirmation, plus `beforeunload`.
   - **Switching scope with staged edits.** A pending edit belongs to its scope. Switching scope
     never re-targets or hides it. The bar reads "3 thay đổi chờ áp dụng tại cửa hàng X", and the
     review groups pending edits by scope.
   - **Who applies what.** The review names each pending value's author and time, and the
     applying person sees everything they are about to make live (decision 3).
7. **A node whose write cannot be separated from its publish keeps ADR-0262's behaviour.**
   `locale`, `store_profile` and capabilities are written by their own publish routes. Their edits
   stay held in the console's memory (at most 64 entries, nothing in browser storage) until each node
   gains an authored store of its own. That change will need its own record.
8. **Old screens stay beside the new area.** The Shared settings screen and the other settings
   screens keep working unchanged, publishing as they do today. Each shows a pointer to its new
   place. There is no per-tenant flag. An old screen is removed only after the new area has run one
   release with no rise in the console step gate and no support report against it. Removing a
   screen is a console change, not an API change: no route is removed.

## Consequences accepted

- An additive admin API change: one optional field, one new token in the publish result, and one
  new preview node. No `pos-proto`, event, port, permission or migration change, and the edge is
  untouched.
- One publish makes live every value saved at its scope, including other people's. The review and
  the confirmations of the other publishes say so. A publish of only some of the saved values at a
  scope does not exist, and is not built.
- A value saved and never applied stays saved. The pending count is the reminder; nothing expires.
- The preview cost of ADR-0262 grows by one node per store: 14 × 50 compilations at most per scope
  load, still bounded and cached for the page view.
- While the old screens stay, a value can be saved in the new area and published from an old
  screen by somebody else. That is decision 3, and the review in the new area shows it as no longer
  pending.
