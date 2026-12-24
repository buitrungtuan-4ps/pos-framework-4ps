# ADR-0279 — POS Console sign-in goes through the organisation's identity provider

**Status** Accepted 2026-12-16 under the owner's approval of Phase 7 (2026-12-16) · **Owner** @maintainers-security ·
**Date** 2026-12-16 · Phase 7 (ISO plan B4, decision Q4) · Relates to [ADR-0034](0034-super-admin-auth.md),
[ADR-0045](0045-first-boot-admin-enrolment.md), [ADR-0067](0067-multi-admin-console-rbac.md),
[ADR-0217](0217-secrets-are-sealed-under-versioned-tenant-keys.md) · ADR-0280

## Context

POS Console accounts sign in with a password (Argon2id) and a mandatory TOTP (ADR-0034,
ADR-0067). Each account is created and removed in the console, separately from the organisation's
directory, so a leaver keeps console access until someone remembers it (risk R13;
A.5.16–A.5.18). The owner chose single sign-on through Google Workspace with OpenID Connect, and
TOTP kept for break-glass accounts (Q4).

## Decision

1. **OpenID Connect, authorisation code flow with PKCE**, against one issuer per POS Cloud,
   configured in `cloud.toml` `[sso]`: `issuer` (for Google Workspace
   `https://accounts.google.com`), `client_id`, `allowed_domains` (matched against the ID token's
   `hd` claim and the email's domain), and the client secret sealed like other secrets (ADR-0217).
   Absent `[sso]`, the console works exactly as today.
2. **Who gets in is still the console's decision.** A verified ID token (signature by the issuer's
   published JWKS, `iss`, `aud` = `client_id`, `exp`, `nonce`, `email_verified`) signs in only an
   **existing, active** console admin whose email matches; it creates no account and grants no role.
   Disabling the person in the directory ends their next sign-in; sessions keep the existing cap.
3. **Password + TOTP becomes break-glass.** With `[sso]` set, password sign-in is accepted only for
   accounts marked `break_glass` (at most three per tenant, marked by a super-admin, audited); every
   other account is told to use single sign-on. A break-glass sign-in raises an alert and an audit
   entry. The first super-admin enrolment (ADR-0045) is a break-glass account.
4. **Verification uses what the workspace already compiles.** RS256 and ES256 signatures are
   checked with `ring` (already in the lockfile through rustls), made a direct dependency of
   `pos-cloud-api`; discovery and JWKS are fetched with the existing HTTPS client and cached for at
   most an hour, refetched once on an unknown `kid`. No OIDC framework crate.
5. **Additive surfaces**: `GET /admin/auth/sso/start` (redirects to the issuer with `state`, `nonce`
   and the PKCE challenge, kept server-side for 10 minutes) and `GET /admin/auth/sso/callback`; an
   `sso_subject` stored on the admin record at first sign-in and required to match afterwards. The
   permission and API snapshots only grow.

6. **The client and its secret are the deployer's (ADR-0280).** The deploying organisation
   registers the OAuth client in its own identity provider and pastes the client id and secret into
   its own POS Cloud; the repository ships none, and no upstream or vendor client is ever used. The
   Owner rotates the secret self-service: create a second secret at the identity provider, paste it
   on the POS Console Keys screen (the cloud tries the new one and keeps the old until a sign-in
   succeeds with the new), then delete the old one at the provider. Losing it only stops SSO;
   break-glass accounts still sign in and paste a new one.

## Consequences

- Joining and leaving follow the directory; the quarterly access review reads who signed in how
  and when.
- An identity-provider outage leaves only the break-glass accounts able to sign in, which is why
  they exist.
- One more secret (the OIDC client secret) in the key register, generated at the deployer's
  identity provider and rotated by the deployer's Owner (decision 6).
