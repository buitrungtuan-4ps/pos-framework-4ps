# ADR-0352 — What is published starts at launch, and code for earlier data is removed

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Amends, until launch only, the removal rule of
[ADR-0017](0017-migrations.md) and [ADR-0111](0111-a-second-origin-may-address-the-edge.md) · Supersedes
[ADR-0305](0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md) decision 6,
[ADR-0332](0332-the-guest-pages-own-files-may-weigh-eighteen-and-a-half-kilobytes-gzip-for-hydration.md)
decisions 3 and 4, and the accepted query form of
[ADR-0324](0324-the-guest-page-is-independent-regions-on-a-static-shell.md) decision 5

## Context

The rule that a published field, event, route or column is never removed protects stores in service.
There are none. Meanwhile the code carries branches for databases, printed codes, sessions and releases
that only the test server ever had. After launch, stores will run several releases at once, and the
means of that must stay.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep everything | Every reader pays for data that cannot occur; tests cover shapes nobody will send |
| B | Remove every branch that names an older release | Removes the means of mixed releases with it |
| C | **Remove what serves earlier data; keep what lets a release be read by the one before or after it** | Each case is judged; the test is decision 1 |

**C.**

## Decision

1. **The test.** Code is removed when the only thing that can reach it is a database row, a printed
   code, a session, a local file key or a release from before launch. It stays when a store and a cloud
   one release apart can reach it: an optional field read as its default, a heartbeat fact that may be
   absent, an unknown permission or setting that is ignored.
2. **The snapshots are cut once, at launch.** Until `migrations/FROZEN` exists (ADR-0350), a pull
   request may remove a line from `docs/snapshots/` when it cites this record and a human reviewer
   approves it. From launch the rule of AGENTS.md applies with no exception.
3. **Removed.**
   - The rollup's one-row form: the `rollups` table, its load and save, and the first-pass split.
   - The old-address report of the guest page: the header, the in-memory record, the console's field
     and notice. The `/qr/` shell stays, as the store address falls back to it. The page's weight
     ceiling falls by the bytes freed.
   - The table token in the query of the menu and status reads. The stream keeps it.
   - The single-credential admin: the `super_admin` table and a session with no admin.
   - The sealing secret from before tenant keys.
   - The store's local file keys that a setting replaced (ADR-0160 decision 6).
   - The one-time setting of each store's QR switch, and with it `data_migrations` if nothing else
     then uses it.
   - The console's redirects for addresses from before the tenant prefix.
   - Each field marked deprecated in favour of another, once its pull request shows no caller.
4. **Kept.**
   - The previous table-token secret and its overlap: rotation happens after launch too.
   - Every optional field and absent-fact reading between store and cloud.
   - The edge-release gates on a package and on a menu's option links.
   - The Shared settings screen. It is the editor the Settings area still links to, not a reading of
     old data, and it goes when that area holds every editor.
5. **A floor at launch.** The launch pull request sets the lowest store release the cloud serves to the
   launch release. A gate that compares against a lower release is deleted there, and not before.
6. **One purpose per pull request.** Each removal is its own, with the test that showed the branch
   deleted with it and a test that the new shape refuses or ignores the old input.

## Configuration

None.

## Consequences accepted

- Test stores, the test cloud and codes printed for them are made again.
- An admin signed in on the test server signs in again; a value sealed before tenant keys is entered
  again.
- After launch nothing here is a precedent. A removal then is a deprecation over two releases.
- Two removals touch sign-in and sealing, and one touches the permission and event snapshots. Each
  needs a human reviewer's approval (AGENTS.md §6).
