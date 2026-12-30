// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The super-admin login flow and its server-side session store
//! ([ADR-0034](../../../../docs/adr/0034-super-admin-auth.md)).
//!
//! [`super`] holds the pure two-factor check ([`SuperAdminCredential::authenticate`](super::SuperAdminCredential::authenticate))
//! and the cookie policy ([`session`](super::session)). This module is the seam that turns them into
//! a login: it loads the stored credential, runs the check, and — on success — mints a session the
//! [`session`](super::session) cookie carries. Three properties carry over from [ADR-0034](../../../../docs/adr/0034-super-admin-auth.md)
//! and are enforced here:
//!
//!  * **No oracle.** A wrong password, a wrong code, a replayed code, and a not-yet-provisioned admin
//!    all collapse to the same [`LoginDenied::Invalid`] — a single generic `401`. The specific reason
//!    stays in the server's log. A store outage is [`LoginDenied::StoreUnavailable`] instead — a
//!    retryable `503`, because the caller's credentials may be perfectly good.
//!  * **Single-use codes survive a crash.** The matched TOTP step is recorded *before* the session is
//!    written, so even a retried login cannot mint two sessions from one code.
//!  * **Only a hash is stored.** The cookie carries a 256-bit random token; the store keeps only its
//!    `SHA-256`, so a database read yields no usable session — the same posture as the API-key secret.
//!
//! Like the rest of [`crate::auth`], the module is **pure and deterministic**: the clock is a
//! [`ClockSource`] parameter and the session token is minted from a CSPRNG at the binary edge
//! (`pos_cloud::http`) and passed in, so every rule here is unit-tested with no clock and no entropy.

use core::fmt;
use core::future::Future;

use axum::http::HeaderMap;
use axum::http::header::COOKIE;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use pos_proto::determinism::ClockSource;
use pos_proto::error::ErrorStatus;
use pos_proto::time::Timestamp;

use crate::response::{api_error, service_unavailable};

use super::SuperAdminCredential;
use super::session::COOKIE_NAME;

/// The stored super-admin credential and the last TOTP step it has used.
///
/// There is exactly one super-admin ([ADR-0034](../../../../docs/adr/0034-super-admin-auth.md)); this is
/// its persisted form. `last_used_totp_step` is `None` until the first successful login, and only ever
/// moves forward, which is what makes a code single-use across process restarts.
#[derive(Clone)]
pub struct AdminCredential {
    /// The password hash and TOTP secret, in the pure form [`SuperAdminCredential::authenticate`]
    /// consumes.
    pub credential: SuperAdminCredential,
    /// The newest TOTP step already spent, or `None` if the admin has never logged in.
    pub last_used_totp_step: Option<u64>,
}

impl fmt::Debug for AdminCredential {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `credential` redacts its own secrets; the step is not sensitive.
        formatter
            .debug_struct("AdminCredential")
            .field("credential", &self.credential)
            .field("last_used_totp_step", &self.last_used_totp_step)
            .finish()
    }
}

/// One admin's identity *and* their own credential — what a sign-in authenticates against
/// ([ADR-0119](../../../../docs/adr/0119-each-admin-signs-in-as-themselves.md)).
///
/// [`AdminCredential`] is the single `super_admin` row; this is one `admin_users` row. The columns
/// have existed since the table did and were written by the invite-acceptance route from the day it
/// shipped — they were simply never read, so an invited admin could never sign in and every session
/// was bound to whichever owner row came back first. This type is the read that closes that.
///
/// [`AdminUser`] is deliberately kept as a separate field rather than flattened: it is the safe half,
/// and it is what a caller hands on to [`AdminContext`]. `credential` redacts its own secrets, so a
/// derived [`fmt::Debug`] cannot leak the hash or the TOTP seed.
#[derive(Debug, Clone)]
pub struct AdminLogin {
    /// The admin's identity, role and status — safe to serialise.
    pub user: AdminUser,
    /// Their own password hash, TOTP secret, and newest step spent.
    pub credential: AdminCredential,
}

/// A console admin's role — the least-privilege tier its session is granted
/// ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md)). This is the stable vocabulary the
/// schema and seam store; the role→permission templates (the compile-forced §9-style registry) land
/// in a later G1 slice and are built on top of these variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AdminRole {
    /// Everything, including managing other admins. There is always at least one active owner.
    Owner,
    /// All tenant data; cannot manage admins.
    Admin,
    /// Day-to-day operations: devices, activation, webhooks, config publish.
    Ops,
    /// Read-only.
    Viewer,
}

impl AdminRole {
    /// Every role, in privilege order — for enumeration and the console picker.
    pub const ALL: &'static [Self] = &[Self::Owner, Self::Admin, Self::Ops, Self::Viewer];

    /// The token stored in PostgreSQL and carried on the wire.
    #[must_use]
    pub const fn as_token(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::Ops => "ops",
            Self::Viewer => "viewer",
        }
    }

    /// Parses a stored token, or `None` if it names no known role. An unrecognised value fails closed
    /// (the caller treats it as no role) rather than being coerced to a privileged default.
    #[must_use]
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|role| role.as_token() == token)
    }
}

/// Whether an admin can sign in. `Suspended` keeps the row and its history but refuses new sessions —
/// the off-boarding path that does not destroy the audit trail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AdminStatus {
    /// In use — can sign in.
    Active,
    /// Retired — cannot sign in; kept for history.
    Suspended,
}

impl AdminStatus {
    /// Both statuses. [`Self::from_token`] and the refusal that lists what `status` accepts are both
    /// derived from this, so adding a variant updates them instead of leaving them stale.
    pub const ALL: &'static [Self] = &[Self::Active, Self::Suspended];

    /// The token stored in PostgreSQL and carried on the wire.
    #[must_use]
    pub const fn as_token(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Suspended => "suspended",
        }
    }

    /// Parses a stored token, or `None` if it names no known status. Derived from [`Self::ALL`] and
    /// [`Self::as_token`] rather than a second hand-written match, as [`AdminRole::from_token`] is.
    #[must_use]
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|status| status.as_token() == token)
    }
}

/// A console admin as listed — identity and role, never the credential. Safe to serialise to the
/// console: it carries no password hash and no TOTP secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct AdminUser {
    /// The admin's ULID id (a string; minted at the HTTP edge).
    pub id: String,
    /// The login identity. Unique case-insensitively across admins.
    pub email: String,
    /// The display name.
    pub name: String,
    /// The role that decides the session's permissions.
    pub role: AdminRole,
    /// Whether the admin can sign in.
    pub status: AdminStatus,
}

/// The input to provisioning a new console admin: identity, role, and the freshly-hashed credential
/// ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md)). `password_phc` is the Argon2id PHC
/// string and `totp_secret` the raw RFC 6238 secret, both minted at the HTTP edge exactly as
/// first-boot enrolment does; a new admin starts `active`.
///
/// [`fmt::Debug`] redacts the password hash and the TOTP secret, so neither can reach a log through a
/// derived `Debug`.
#[derive(Clone)]
pub struct NewAdminUser {
    /// The admin's ULID id.
    pub id: String,
    /// The login identity — the caller passes it already normalised (trimmed, lower-case); uniqueness
    /// is enforced case-insensitively regardless.
    pub email: String,
    /// The display name.
    pub name: String,
    /// The role to grant.
    pub role: AdminRole,
    /// The Argon2id PHC string — the hash, never the password.
    pub password_phc: String,
    /// The raw RFC 6238 TOTP shared secret.
    pub totp_secret: Vec<u8>,
}

impl fmt::Debug for NewAdminUser {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NewAdminUser")
            .field("id", &self.id)
            .field("email", &self.email)
            .field("name", &self.name)
            .field("role", &self.role)
            .field("password_phc", &"<redacted>")
            .field("totp_secret", &"<redacted>")
            .finish()
    }
}

/// A pending or accepted invitation, as listed ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md)).
/// Carries no token — only its `SHA-256` is ever stored — so this is safe to serialise to the console.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct AdminInvite {
    /// The invite's ULID id.
    pub id: String,
    /// The address the invitee will sign in with once they accept.
    pub email: String,
    /// The display name the accepted admin will carry.
    pub name: String,
    /// The role the accepted admin will be granted.
    pub role: AdminRole,
    /// The id of the admin who issued the invite.
    pub invited_by: String,
    /// Whether the invite has been accepted (its self-enrolment completed).
    pub accepted: bool,
}

/// The input to minting an invitation: identity, role, the inviter, the single-use token's hash, and
/// the expiry ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md)). Only
/// `SHA-256(token)` is stored; the raw token reaches the invitee once (the copy-invite-link the
/// inviter hands over out-of-band) and is never persisted — the same posture as the session token.
#[derive(Debug, Clone)]
pub struct NewAdminInvite {
    /// The invite's ULID id.
    pub id: String,
    /// The invitee's email (normalised — trimmed, lower-case; unique case-insensitively enforced).
    pub email: String,
    /// The display name.
    pub name: String,
    /// The role to grant on acceptance.
    pub role: AdminRole,
    /// `SHA-256` of the single-use invite token.
    pub token_hash: [u8; 32],
    /// The id of the admin issuing the invite.
    pub invited_by: String,
    /// When the invite stops being acceptable (Unix milliseconds).
    pub expires_at: Timestamp,
}

/// A live admin session, as the role-aware guard reads it: the id of the admin it belongs to, or
/// `None` for a legacy session minted before multi-admin
/// ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSession {
    /// The [`AdminUser`] id the session belongs to, or `None` for a pre-multi-admin session.
    pub admin_id: Option<String>,
}

/// The acting admin behind an authenticated `/admin` request — the identity a role-gated route
/// checks its required [`ConsolePermission`](super::console_rbac::ConsolePermission) against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminContext {
    /// The signed-in admin.
    pub admin: AdminUser,
}

/// The columns of a session to mint, computed at the HTTP edge and handed to
/// [`AdminStore::create_session`] ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md)
/// slice 4). `expires_at` is the first idle boundary (`now + idle_ttl`), `absolute_expires_at` the
/// hard cap (`now + absolute_ttl`) the sliding TTL can never pass, and `idle_ttl_ms` the window a
/// real request slides the session forward by. `ip`/`user_agent` are captured so the admin can
/// recognise the session in their own session list; both are optional (a request may carry neither).
#[derive(Debug, Clone)]
pub struct NewAdminSession {
    /// `SHA-256(token)` — what the store keys the row by; the token itself is never stored.
    pub token_hash: [u8; 32],
    /// When the session was minted, from the clock (Unix-ms `Timestamp`).
    pub created_at: Timestamp,
    /// When the session next expires if it is not slid before then.
    pub expires_at: Timestamp,
    /// The absolute ceiling the sliding TTL can never pass.
    pub absolute_expires_at: Timestamp,
    /// The idle window a real guarded request slides the session forward by, in milliseconds.
    pub idle_ttl_ms: i64,
    /// The `admin_users` id the session belongs to, or `None` for a legacy session.
    pub admin_id: Option<String>,
    /// The client IP the session was minted for, if known.
    pub ip: Option<String>,
    /// The client user-agent the session was minted for, if known.
    pub user_agent: Option<String>,
}

/// One of an admin's own live sessions, as listed for the self-service "my sessions" view
/// ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md) slice 4). Carries the session's
/// opaque revocation handle (`token_hash`, the `SHA-256` of the token — never reversible to it) and
/// the accountability details, never the token itself, so it is safe to serialise to the console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummary {
    /// `SHA-256(token)` — the opaque handle the console revokes this session by.
    pub token_hash: [u8; 32],
    /// The client IP the session was minted for, if it was known.
    pub ip: Option<String>,
    /// The client user-agent the session was minted for, if it was known.
    pub user_agent: Option<String>,
    /// When the session was minted.
    pub created_at: Timestamp,
    /// When the session currently expires, after any sliding.
    pub expires_at: Timestamp,
}

/// The super-admin store: the one credential, and the server-side session table
/// ([ADR-0034](../../../../docs/adr/0034-super-admin-auth.md)). A table in `store-postgres`; a fake in
/// tests.
///
/// [ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md) extends this seam with the
/// multi-admin surface — provisioning, listing and role/status management of named
/// [`AdminUser`]s over the `admin_users` table. The single-super-admin methods stay for now: the
/// login flow and session guard migrate onto `admin_users` in a later slice, so through the
/// transition both the legacy credential and the new user table are readable.
///
/// Sessions are keyed by `SHA-256(token)`, never the token, so nothing this store holds can be
/// replayed as a live session if the table leaks.
pub trait AdminStore {
    /// Loads the single super-admin credential, or `None` if one has not been provisioned yet.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] only if the store itself could not be read — never for an absent admin,
    /// which is `Ok(None)`.
    fn load_credential(
        &self,
    ) -> impl Future<Output = Result<Option<AdminCredential>, AdminStoreError>> + Send;

    /// Provisions the single super-admin credential *if none exists yet* — the first-boot enrolment
    /// ([ADR-0045](../../../../docs/adr/0045-first-boot-admin-enrolment.md)). `password_phc` is the
    /// Argon2id PHC string and `totp_secret` the raw shared secret. Returns whether it created the
    /// credential: `Ok(false)` means one was already provisioned and nothing was written, so the
    /// caller refuses the enrolment rather than replacing a live admin.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn provision_credential(
        &self,
        password_phc: String,
        totp_secret: Vec<u8>,
    ) -> impl Future<Output = Result<bool, AdminStoreError>> + Send;

    /// Records `step` as the newest TOTP step spent, advancing the stored value only forward so a
    /// concurrent or replayed login cannot lower it. Idempotent for a step already recorded.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn record_totp_step(
        &self,
        step: u64,
    ) -> impl Future<Output = Result<(), AdminStoreError>> + Send;

    /// Persists a session ([`NewAdminSession`]) — its token hash, its sliding/absolute expiries and
    /// idle window, the owning admin, and the client IP/user-agent it was minted for.
    ///
    /// `admin_id` is the [`AdminUser`] the session belongs to, or `None` for a legacy session minted
    /// before multi-admin ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md)); a
    /// `None`-owned session is still valid but resolves to no specific admin.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn create_session(
        &self,
        session: NewAdminSession,
    ) -> impl Future<Output = Result<(), AdminStoreError>> + Send;

    /// Whether a session with `token_hash` exists and has not expired as of `now`.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be read.
    fn session_is_valid(
        &self,
        token_hash: [u8; 32],
        now: Timestamp,
    ) -> impl Future<Output = Result<bool, AdminStoreError>> + Send;

    /// The live session for `token_hash` as of `now`, with the id of the admin it belongs to — or
    /// `None` if there is no live session. The role-aware guard's lookup
    /// ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md)): a `Some(LiveSession)` whose
    /// `admin_id` is `None` is a legacy session (minted before multi-admin).
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be read.
    fn session_admin(
        &self,
        token_hash: [u8; 32],
        now: Timestamp,
    ) -> impl Future<Output = Result<Option<LiveSession>, AdminStoreError>> + Send;

    /// Revokes the session with `token_hash`. Idempotent: revoking an absent session is `Ok(())`.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn revoke_session(
        &self,
        token_hash: [u8; 32],
    ) -> impl Future<Output = Result<(), AdminStoreError>> + Send;

    /// Lists `admin_id`'s own live sessions (not expired as of `now`), newest first — the self-service
    /// "my sessions" view ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md) slice 4).
    /// Scoped to the one admin, so no admin sees another's sessions.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be read.
    fn list_admin_sessions(
        &self,
        admin_id: &str,
        now: Timestamp,
    ) -> impl Future<Output = Result<Vec<SessionSummary>, AdminStoreError>> + Send;

    /// Revokes one of `admin_id`'s own sessions by `token_hash`, scoped so an admin can only revoke a
    /// session that is theirs. Returns `Ok(false)` if none matched (absent, or not owned by them).
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn revoke_admin_session(
        &self,
        admin_id: &str,
        token_hash: [u8; 32],
    ) -> impl Future<Output = Result<bool, AdminStoreError>> + Send;

    /// Revokes all of `admin_id`'s sessions except `except_token_hash` (their current one) — "sign out
    /// everywhere else". Returns how many were revoked.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn revoke_other_admin_sessions(
        &self,
        admin_id: &str,
        except_token_hash: [u8; 32],
    ) -> impl Future<Output = Result<u64, AdminStoreError>> + Send;

    // ---- Credential recovery + rotation ([ADR-0067] slice 6) ----

    /// Replaces the super-admin's TOTP secret with `secret` and resets the last-used step, so the
    /// freshly-enrolled authenticator's codes verify from step zero. The credential login checks is
    /// the super-admin one, so this is the secret a signed-in admin rotates when re-enrolling.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn rotate_totp_secret(
        &self,
        secret: Vec<u8>,
    ) -> impl Future<Output = Result<(), AdminStoreError>> + Send;

    /// Replaces `admin_id`'s recovery codes with `codes` — regenerating the set invalidates whatever
    /// was there. Only the `SHA-256` of each code is stored.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn store_recovery_codes(
        &self,
        admin_id: &str,
        codes: Vec<NewRecoveryCode>,
    ) -> impl Future<Output = Result<(), AdminStoreError>> + Send;

    /// Consumes an unused recovery code for `admin_id` matching `code_hash`, single-use: the first
    /// caller to match an unused code claims it (stamping `used_at = now`); a replay, or a code that
    /// was never issued, matches nothing. Returns whether this call claimed a code.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn consume_recovery_code(
        &self,
        admin_id: &str,
        code_hash: [u8; 32],
        now: Timestamp,
    ) -> impl Future<Output = Result<bool, AdminStoreError>> + Send;

    /// How many of `admin_id`'s recovery codes are still unused — for the "N codes left" display,
    /// never the codes themselves.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be read.
    fn count_recovery_codes(
        &self,
        admin_id: &str,
    ) -> impl Future<Output = Result<u64, AdminStoreError>> + Send;

    // ---- Multi-admin surface ([ADR-0067]) ----

    /// Provisions a new console admin. Returns `Ok(false)` without writing when an admin with the
    /// same email (compared case-insensitively) already exists, so a caller never silently replaces
    /// one.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn create_admin_user(
        &self,
        user: NewAdminUser,
    ) -> impl Future<Output = Result<bool, AdminStoreError>> + Send;

    /// Lists every console admin — identity and role only, never a credential.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be read.
    fn list_admin_users(
        &self,
    ) -> impl Future<Output = Result<Vec<AdminUser>, AdminStoreError>> + Send;

    /// The admin with `id`, or `None` if there is none.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be read.
    fn get_admin_user(
        &self,
        id: &str,
    ) -> impl Future<Output = Result<Option<AdminUser>, AdminStoreError>> + Send;

    /// The admin whose email matches `email` case-insensitively, or `None` — the login-identity
    /// lookup.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be read.
    fn find_admin_user_by_email(
        &self,
        email: &str,
    ) -> impl Future<Output = Result<Option<AdminUser>, AdminStoreError>> + Send;

    /// Sets an admin's role. Returns `Ok(false)` if no admin has `id`.
    ///
    /// The last-owner invariant is the caller's to uphold (via [`count_active_owners`](Self::count_active_owners));
    /// this method is the mechanism, not the policy.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn set_admin_user_role(
        &self,
        id: &str,
        role: AdminRole,
    ) -> impl Future<Output = Result<bool, AdminStoreError>> + Send;

    /// Sets an admin's status (active/suspended). Returns `Ok(false)` if no admin has `id`.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn set_admin_user_status(
        &self,
        id: &str,
        status: AdminStatus,
    ) -> impl Future<Output = Result<bool, AdminStoreError>> + Send;

    /// How many admins are both `owner` and `active`. Callers check this before a demotion or a
    /// suspension to keep the "always at least one active owner" invariant
    /// ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md)).
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be read.
    fn count_active_owners(&self) -> impl Future<Output = Result<u64, AdminStoreError>> + Send;

    // ---- Per-admin sign-in ([ADR-0119]) ----

    /// The admin whose email matches `email` case-insensitively, **with their credential**, or
    /// `None` — the read [`login`] authenticates against
    /// ([ADR-0119](../../../../docs/adr/0119-each-admin-signs-in-as-themselves.md)).
    ///
    /// Separate from [`find_admin_user_by_email`](Self::find_admin_user_by_email) rather than a
    /// widening of it: only the sign-in path has any business holding a password hash and a TOTP
    /// secret, and a listing route that reached for the wrong method would serialise both.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] only if the store itself could not be read — never for an absent admin,
    /// which is `Ok(None)`.
    fn find_admin_login_by_email(
        &self,
        email: &str,
    ) -> impl Future<Output = Result<Option<AdminLogin>, AdminStoreError>> + Send;

    /// Records `step` as the newest TOTP step **`admin_id`** has spent, advancing only forward — the
    /// per-admin form of [`record_totp_step`](Self::record_totp_step)
    /// ([ADR-0119](../../../../docs/adr/0119-each-admin-signs-in-as-themselves.md)).
    ///
    /// Per-admin is not a tidiness point. The single-row version burns a step for *everybody*, so
    /// admin A signing in at step *N* would make admin B's perfectly valid code in the same
    /// 30-second window look like a replay — an availability bug that only appears once a second
    /// admin exists, which is exactly when per-admin login starts being used. Monotone and
    /// idempotent, as the global one is.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn record_admin_totp_step(
        &self,
        admin_id: &str,
        step: u64,
    ) -> impl Future<Output = Result<(), AdminStoreError>> + Send;

    /// Replaces `admin_id`'s TOTP secret with `secret` and resets *their* last-used step, so the
    /// freshly-enrolled authenticator's codes verify from step zero — the per-admin form of
    /// [`rotate_totp_secret`](Self::rotate_totp_secret)
    /// ([ADR-0119](../../../../docs/adr/0119-each-admin-signs-in-as-themselves.md)).
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn rotate_admin_totp_secret(
        &self,
        admin_id: &str,
        secret: Vec<u8>,
    ) -> impl Future<Output = Result<(), AdminStoreError>> + Send;

    // ---- Invitations ([ADR-0067]) ----

    /// Records a pending invitation, keyed for acceptance by its token hash.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn create_invite(
        &self,
        invite: NewAdminInvite,
    ) -> impl Future<Output = Result<(), AdminStoreError>> + Send;

    /// The still-acceptable invitation whose token hashes to `token_hash` as of `now` — pending
    /// (not yet accepted) and not expired — or `None`. The self-enrolment lookup.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be read.
    fn find_pending_invite_by_token(
        &self,
        token_hash: [u8; 32],
        now: Timestamp,
    ) -> impl Future<Output = Result<Option<AdminInvite>, AdminStoreError>> + Send;

    /// Marks the invite `id` accepted at `accepted_at`, atomically and single-use: returns `Ok(true)`
    /// only if this call is the one that claimed a still-pending invite, `Ok(false)` if it was
    /// already accepted (or absent), so a replayed acceptance cannot enrol twice.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn mark_invite_accepted(
        &self,
        id: &str,
        accepted_at: Timestamp,
    ) -> impl Future<Output = Result<bool, AdminStoreError>> + Send;

    /// Lists the invitations still pending (not accepted and not expired as of `now`), for the
    /// console's pending-invites view.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be read.
    fn list_pending_invites(
        &self,
        now: Timestamp,
    ) -> impl Future<Output = Result<Vec<AdminInvite>, AdminStoreError>> + Send;

    /// Revokes (deletes) a pending invitation by id. Returns `Ok(false)` if none matched. Idempotent.
    ///
    /// # Errors
    ///
    /// [`AdminStoreError`] if the store could not be written.
    fn revoke_invite(&self, id: &str)
    -> impl Future<Output = Result<bool, AdminStoreError>> + Send;
}

/// A failure of the admin store itself — the database is unreachable — as distinct from a wrong
/// credential (which is a verdict, not an error) or an absent admin (which is `Ok(None)`).
#[derive(Debug, thiserror::Error)]
#[error("the admin store failed: {0}")]
pub struct AdminStoreError(String);

impl AdminStoreError {
    /// A store failure carrying a human-readable reason (for the server's log).
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// An admin sign-in request: who is signing in, their password, and the current TOTP code.
///
/// `email` is **optional**, and that is the one load-bearing choice in
/// [ADR-0119](../../../../docs/adr/0119-each-admin-signs-in-as-themselves.md). The upgrade to `admin_users` gave the
/// only admin every existing installation has a synthetic, non-routable address
/// ([`IMPLICIT_OWNER_EMAIL`]) that nobody has seen and no route can change, so requiring the field
/// would lock out every installation on the day this deployed. Absent, it resolves to the single
/// admin when there is exactly one — which is every installation today — and is refused once there
/// are two, which is exactly when guessing would start being wrong.
///
/// [`fmt::Debug`] redacts the password and any recovery code, so a logged request cannot leak either.
/// The email is not redacted: it is the identity, and it is what the log needs to attribute a failed
/// attempt.
#[derive(Clone, Deserialize, utoipa::ToSchema)]
pub struct LoginRequest {
    /// Who is signing in. Absent resolves to the single admin; see the type's own note.
    #[serde(default)]
    pub email: Option<String>,
    /// The admin's password.
    pub password: String,
    /// The current 6-digit TOTP code. Ignored when a `recovery_code` is present.
    #[serde(default)]
    pub totp_code: String,
    /// A one-time recovery code, used in place of the TOTP second factor when the authenticator is
    /// lost ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md) slice 6). Absent for an
    /// ordinary password + TOTP sign-in.
    #[serde(default)]
    pub recovery_code: Option<String>,
}

impl fmt::Debug for LoginRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LoginRequest")
            .field("email", &self.email)
            .field("password", &"<redacted>")
            .field("totp_code", &self.totp_code)
            .field(
                "recovery_code",
                &self.recovery_code.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// Why a sign-in was refused.
///
/// Every credential problem — wrong password, wrong or replayed code, no admin provisioned — is one
/// [`Invalid`](Self::Invalid), so the client cannot tell them apart. Only the store being down is
/// distinguished, as a retryable `503`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginDenied {
    /// The credentials did not authenticate. A single generic `401`.
    Invalid,
    /// The admin store could not be reached. A retryable `503`.
    StoreUnavailable,
}

impl IntoResponse for LoginDenied {
    fn into_response(self) -> Response {
        match self {
            // No `details`: naming what was wrong about a sign-in attempt tells a guesser which
            // half to vary. The message is deliberately the same whichever half failed.
            Self::Invalid => api_error(ErrorStatus::Unauthenticated, "sign-in failed"),
            Self::StoreUnavailable => service_unavailable("sign-in"),
        }
    }
}

/// Why a session check failed. Mirrors [`LoginDenied`]: an absent or invalid session is `401`, a
/// store outage is a retryable `503`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionDenied {
    /// No session cookie, or one that names no live session.
    Unauthorized,
    /// The admin store could not be reached.
    StoreUnavailable,
}

impl IntoResponse for SessionDenied {
    fn into_response(self) -> Response {
        match self {
            Self::Unauthorized => api_error(ErrorStatus::Unauthenticated, "unauthorized"),
            Self::StoreUnavailable => service_unavailable("sign-in"),
        }
    }
}

/// Everything about the session a successful [`login`] mints, computed at the HTTP edge: the CSPRNG
/// token, how long it may idle, its absolute ceiling, and the client details captured for the admin's
/// own session list ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md) slice 4).
///
/// `idle_ttl_secs` is the sliding idle window and `absolute_ttl_secs` the hard cap it can never pass;
/// a real guarded request slides the session forward by the idle window up to the cap
/// ([`authenticated_admin`]).
#[derive(Debug, Clone)]
pub struct SessionMint<'a> {
    /// The 256-bit CSPRNG session token, minted by the caller (`pos_cloud::http`); only its hash is
    /// stored, and the same token goes into the [`session`](super::session) cookie.
    pub token: &'a str,
    /// The idle window, in seconds: a session left idle longer than this expires.
    pub idle_ttl_secs: u64,
    /// The absolute ceiling, in seconds: a session can never live past `now + absolute_ttl_secs`,
    /// however active it is.
    pub absolute_ttl_secs: u64,
    /// The client IP the session is minted for, if known.
    pub ip: Option<&'a str>,
    /// The client user-agent the session is minted for, if known.
    pub user_agent: Option<&'a str>,
}

/// Authenticates an admin login and, on success, persists a session for `mint.token` bound to the
/// admin who actually signed in.
///
/// Each admin authenticates against **their own** row
/// ([ADR-0119](../../../../docs/adr/0119-each-admin-signs-in-as-themselves.md)): the credential
/// `admin_users` has always stored per admin, and which the invite-acceptance route has
/// written for every invited admin, is now the credential this reads. Before that it read the single
/// `super_admin` row, so an invited admin could never sign in at all and every session was attributed
/// to whichever active owner the store returned first.
///
/// `request.email` is optional and resolves per [`resolve_login`]. Everything else is unchanged from
/// ADR-0034: both factors are checked before any verdict
/// ([`SuperAdminCredential::authenticate`]), the matched TOTP step is burned *before* the session is
/// written, and the session is stored as `SHA-256(mint.token)` — never the token itself.
/// `mint.token` is minted from a CSPRNG by the caller (`pos_cloud::http`); the same token goes into the
/// [`session`](super::session) cookie so the browser can present it, and its hash is what this
/// stores. The session carries a sliding idle TTL (`mint.idle_ttl_secs`) bounded by an absolute cap
/// (`mint.absolute_ttl_secs`).
///
/// # Errors
///
/// [`LoginDenied::Invalid`] for any credential problem (a single generic refusal), or
/// [`LoginDenied::StoreUnavailable`] if the store could not be read or written.
pub async fn login<A, C>(
    store: &A,
    clock: &C,
    request: &LoginRequest,
    mint: &SessionMint<'_>,
) -> Result<(), LoginDenied>
where
    A: AdminStore,
    C: ClockSource,
{
    let now = clock.now();
    let Some(admin) = resolve_login(store, request.email.as_deref()).await? else {
        // No such admin, no admin at all, or an ambiguous omitted email. All the same generic
        // refusal: whether an address exists is not a distinction worth handing out, and neither is
        // how many admins the installation has.
        return Err(LoginDenied::Invalid);
    };
    if admin.user.status != AdminStatus::Active {
        // Suspended keeps the row and its history but refuses new sessions. Same generic refusal as a
        // wrong password — "this address is suspended" would confirm the address.
        return Err(LoginDenied::Invalid);
    }
    // The second factor: a one-time recovery code stands in for TOTP when the authenticator is lost
    // ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md) slice 6). Either way both factors
    // are weighed before a single generic Invalid — the no-oracle rule (ADR-0034).
    let presented_recovery = request
        .recovery_code
        .as_deref()
        .map(str::trim)
        .filter(|code| !code.is_empty());
    if let Some(code) = presented_recovery {
        // The password must verify before a code is consumed, so a wrong-password attempt can never
        // burn a valid code (a denial of service on recovery); the consume is atomic and single-use.
        // The codes consumed are this admin's own — before ADR-0119 they were the first owner's,
        // whoever presented them.
        let password_ok = admin
            .credential
            .credential
            .password_matches(&request.password);
        let recovered = if password_ok {
            store
                .consume_recovery_code(&admin.user.id, hash_recovery_code(code), now)
                .await
                .map_err(|_| LoginDenied::StoreUnavailable)?
        } else {
            false
        };
        if !recovered {
            return Err(LoginDenied::Invalid);
        }
    } else {
        // Password + TOTP, both evaluated inside `authenticate`. Burn the matched step before the
        // session is written, so the same code — and any earlier one — can never mint a second. The
        // step is recorded against *this* admin: burning it globally would refuse a second admin's
        // valid code in the same 30-second window as a replay.
        let authenticated = admin
            .credential
            .credential
            .authenticate(
                &request.password,
                &request.totp_code,
                unix_seconds(now),
                admin.credential.last_used_totp_step,
            )
            .map_err(|_| LoginDenied::Invalid)?;
        store
            .record_admin_totp_step(&admin.user.id, authenticated.totp_step)
            .await
            .map_err(|_| LoginDenied::StoreUnavailable)?;
    }
    let absolute_expires_at = expiry(now, mint.absolute_ttl_secs);
    // The first idle boundary, never past the cap (which only matters under a misconfigured idle ≥
    // absolute — normal config has idle well below the cap, so this is just `now + idle`).
    let expires_at = min_timestamp(expiry(now, mint.idle_ttl_secs), absolute_expires_at);
    store
        .create_session(NewAdminSession {
            token_hash: hash_token(mint.token),
            created_at: now,
            expires_at,
            absolute_expires_at,
            idle_ttl_ms: millis_from_secs(mint.idle_ttl_secs),
            admin_id: Some(admin.user.id),
            ip: mint.ip.map(str::to_owned),
            user_agent: mint.user_agent.map(str::to_owned),
        })
        .await
        .map_err(|_| LoginDenied::StoreUnavailable)?;
    Ok(())
}

/// The admin a sign-in request names, or `None` if it names nobody resolvable
/// ([ADR-0119](../../../../docs/adr/0119-each-admin-signs-in-as-themselves.md) §3–4).
///
/// A present email is looked up directly. An **absent** one resolves to the single admin when the
/// store holds exactly one, and to `None` when it holds none or more than one. That is the whole of
/// the compatibility decision: every installation today has one admin whose address is the synthetic
/// [`IMPLICIT_OWNER_EMAIL`] nobody has seen, so omitting the field must keep working for them — and
/// must stop the moment a second admin makes "the one admin" the wrong answer.
///
/// It opens no enumeration surface. With one admin, omitting the email is equivalent to naming it,
/// so there is nothing to learn; with two or more, an absent email is the same generic refusal as a
/// wrong one. `None` here is never distinguishable from a wrong password at the wire.
///
/// # Errors
///
/// [`LoginDenied::StoreUnavailable`] if the store could not be read.
async fn resolve_login<A>(store: &A, email: Option<&str>) -> Result<Option<AdminLogin>, LoginDenied>
where
    A: AdminStore,
{
    // An empty or whitespace-only field is the same as an absent one: a form that submits `""` for
    // an untouched input must not be told it named an admin called "".
    let named = email.map(str::trim).filter(|email| !email.is_empty());
    let email = if let Some(email) = named {
        email.to_owned()
    } else {
        let admins = store
            .list_admin_users()
            .await
            .map_err(|_| LoginDenied::StoreUnavailable)?;
        // The `else` covers both zero (nobody enrolled) and two-or-more (ambiguous). Matching on the
        // slice rather than testing `len() == 1` is what makes that exhaustive at compile time.
        let [only] = admins.as_slice() else {
            return Ok(None);
        };
        only.email.clone()
    };
    store
        .find_admin_login_by_email(&email)
        .await
        .map_err(|_| LoginDenied::StoreUnavailable)
}

/// Verifies the session cookie on an incoming admin request, as of the clock's current instant.
///
/// The guard every `/admin` route past login uses: it reads the [`session`](super::session) cookie,
/// hashes it, and asks the store whether that session is live.
///
/// # Errors
///
/// [`SessionDenied::Unauthorized`] if the cookie is absent or names no live session;
/// [`SessionDenied::StoreUnavailable`] if the store could not be read.
pub async fn authenticate_session<A, C>(
    store: &A,
    clock: &C,
    headers: &HeaderMap,
) -> Result<(), SessionDenied>
where
    A: AdminStore,
    C: ClockSource,
{
    let token = session_token_from_cookies(headers).ok_or(SessionDenied::Unauthorized)?;
    let valid = store
        .session_is_valid(hash_token(token), clock.now())
        .await
        .map_err(|_| SessionDenied::StoreUnavailable)?;
    if valid {
        Ok(())
    } else {
        Err(SessionDenied::Unauthorized)
    }
}

/// Resolves the acting admin behind an incoming `/admin` request — the role-aware guard the
/// permission-gated routes stand behind ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md)).
///
/// It reads the session cookie, confirms the session is live, and resolves the [`AdminUser`] it
/// belongs to. A session owned by a specific admin resolves to that admin — refused if the admin is
/// suspended or gone, so revoking access takes effect at once. A live legacy session (one minted
/// before multi-admin, with no `admin_id`) resolves to the first active `owner`, so an operator's
/// existing session keeps working across the upgrade. The returned [`AdminContext`] is what a route
/// checks its required [`ConsolePermission`](super::console_rbac::ConsolePermission) against.
///
/// # Errors
///
/// [`SessionDenied::Unauthorized`] if the cookie is absent, names no live session, or the session's
/// admin is suspended or gone; [`SessionDenied::StoreUnavailable`] if the store could not be read.
pub async fn authenticated_admin<A, C>(
    store: &A,
    clock: &C,
    headers: &HeaderMap,
) -> Result<AdminContext, SessionDenied>
where
    A: AdminStore,
    C: ClockSource,
{
    let token = session_token_from_cookies(headers).ok_or(SessionDenied::Unauthorized)?;
    let session = store
        .session_admin(hash_token(token), clock.now())
        .await
        .map_err(|_| SessionDenied::StoreUnavailable)?
        .ok_or(SessionDenied::Unauthorized)?;
    let admin = match session.admin_id {
        // A session bound to a specific admin resolves to that admin — and only while they are still
        // active, so a suspended or deleted admin's live sessions stop authorising at once.
        Some(id) => {
            let admin = store
                .get_admin_user(&id)
                .await
                .map_err(|_| SessionDenied::StoreUnavailable)?
                .ok_or(SessionDenied::Unauthorized)?;
            if admin.status != AdminStatus::Active {
                return Err(SessionDenied::Unauthorized);
            }
            admin
        }
        // A legacy session (minted before multi-admin) belongs to the sole owner.
        None => legacy_session_owner(store).await?,
    };
    Ok(AdminContext { admin })
}

/// Resolves the owner a legacy (pre-multi-admin) session belongs to. The first active `owner` if the
/// table has one; otherwise, only when there are **no admin rows at all** (a pristine install whose
/// `super_admin` was enrolled but not yet mirrored into `admin_users`), a synthetic implicit owner —
/// which is exactly who the single super-admin was, so a valid session is never locked out during the
/// upgrade. A populated table with no active owner is anomalous and refused rather than escalated.
async fn legacy_session_owner<A>(store: &A) -> Result<AdminUser, SessionDenied>
where
    A: AdminStore,
{
    let admins = store
        .list_admin_users()
        .await
        .map_err(|_| SessionDenied::StoreUnavailable)?;
    if let Some(owner) = admins
        .iter()
        .find(|admin| admin.role == AdminRole::Owner && admin.status == AdminStatus::Active)
    {
        Ok(owner.clone())
    } else if admins.is_empty() {
        Ok(implicit_owner())
    } else {
        Err(SessionDenied::Unauthorized)
    }
}

/// The synthetic owner a pristine install falls back to before its `super_admin` is mirrored into
/// `admin_users` — the same identity (id, placeholder email) the migration seeds, so the two agree.
fn implicit_owner() -> AdminUser {
    AdminUser {
        id: IMPLICIT_OWNER_ID.to_owned(),
        email: IMPLICIT_OWNER_EMAIL.to_owned(),
        name: "Owner".to_owned(),
        role: AdminRole::Owner,
        status: AdminStatus::Active,
    }
}

/// The stable sentinel id the migration gives the migrated `owner`, reused by [`implicit_owner`] so a
/// pristine install and a migrated one name the owner identically.
pub const IMPLICIT_OWNER_ID: &str = "00000000000000000000000000";
/// The synthetic, non-routable placeholder email the migrated/implicit owner carries until it is
/// replaced from the console.
pub const IMPLICIT_OWNER_EMAIL: &str = "owner@super-admin.invalid";

/// The id the audit trail records as the actor of a change the cloud makes by itself, with no admin
/// behind it: a store's people published again after a migration changed what roles grant
/// (`crate::people_republish`). It is no ULID, so it is never an admin's id, and no session
/// carries it.
pub const SYSTEM_ACTOR_ID: &str = "system";

/// The synthetic, non-routable email [`system_actor`] carries, as [`IMPLICIT_OWNER_EMAIL`] is for
/// the implicit owner.
pub const SYSTEM_ACTOR_EMAIL: &str = "system@cloud.invalid";

/// The actor a change the cloud makes by itself is recorded under: [`SYSTEM_ACTOR_ID`], with the
/// least role that holds the permission such a change needs. Publishing configuration is Ops's
/// (`console.config.publish`), so the trail never shows the cloud as an owner or an admin. It signs
/// nobody in: no route resolves a session to it.
#[must_use]
pub fn system_actor() -> AdminContext {
    AdminContext {
        admin: AdminUser {
            id: SYSTEM_ACTOR_ID.to_owned(),
            email: SYSTEM_ACTOR_EMAIL.to_owned(),
            name: "System".to_owned(),
            role: AdminRole::Ops,
            status: AdminStatus::Active,
        },
    }
}

/// Revokes the session named by the request's cookie, for logout.
///
/// Idempotent: a request with no session cookie revokes nothing and still succeeds, so the caller
/// can always clear the client cookie afterwards.
///
/// # Errors
///
/// [`AdminStoreError`] if the store could not be written.
pub async fn logout<A>(store: &A, headers: &HeaderMap) -> Result<(), AdminStoreError>
where
    A: AdminStore,
{
    if let Some(token) = session_token_from_cookies(headers) {
        store.revoke_session(hash_token(token)).await?;
    }
    Ok(())
}

/// Reads the super-admin session token from the request's `Cookie` header(s), if present.
fn session_token_from_cookies(headers: &HeaderMap) -> Option<&str> {
    // A request may carry more than one `Cookie` header, and each may pack several `name=value` pairs
    // separated by `; ` — scan them all for ours.
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|header| header.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(name, value)| (name == COOKIE_NAME).then_some(value))
}

/// `SHA-256` of a session token — what the store keeps and looks up, never the token itself.
fn hash_token(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// The stored form of a session token — `SHA-256(token)` — for callers that seed a session directly
/// (tests, or a future admin-tooling path) with the same transform the guard applies to the cookie.
#[must_use]
pub fn hash_session_token(token: &str) -> [u8; 32] {
    hash_token(token)
}

/// The token hash of the session the request's own cookie names, or `None` if it carries none — so a
/// handler can tell which of an admin's listed sessions is the current one, and exclude it from a
/// "sign out everywhere else" ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md) slice 4).
#[must_use]
pub fn current_session_token_hash(headers: &HeaderMap) -> Option<[u8; 32]> {
    session_token_from_cookies(headers).map(hash_token)
}

/// The stored form of a recovery code — `SHA-256` of its *normalised* text
/// ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md) slice 6). Only the hash is ever
/// stored; the code itself reaches the admin once, at generation. Normalisation
/// ([`normalize_recovery_code`]) means the admin may type the code with or without its display
/// dashes and in any case and still match.
#[must_use]
pub fn hash_recovery_code(code: &str) -> [u8; 32] {
    hash_token(&normalize_recovery_code(code))
}

/// Canonicalises a recovery code for hashing: keep only ASCII alphanumerics, lower-cased. So the
/// display form `"a1b2-c3d4-e5f6-a7b8"` and a typed `"A1B2 C3D4 E5F6 A7B8"` hash identically.
fn normalize_recovery_code(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|character| character.to_ascii_lowercase())
        .collect()
}

/// A recovery code to store: its row id (a ULID minted at the edge) and `SHA-256` hash — never the
/// code itself ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md) slice 6).
#[derive(Debug, Clone)]
pub struct NewRecoveryCode {
    /// The row's id (a ULID string).
    pub id: String,
    /// `SHA-256` of the normalised code.
    pub code_hash: [u8; 32],
}

/// The Unix-seconds value TOTP verification consumes, from a millisecond [`Timestamp`]. Clamped at the
/// epoch — a pre-epoch clock is nonsensical here and would only ever fail to verify.
fn unix_seconds(now: Timestamp) -> u64 {
    u64::try_from(now.as_milliseconds_since_epoch().max(0)).unwrap_or(0) / 1000
}

/// `now + ttl_secs`, saturating. On overflow past the representable range the expiry falls back to
/// `now` — an already-expired session, which fails safe (the login just has to be retried) rather
/// than minting one that never dies.
fn expiry(now: Timestamp, ttl_secs: u64) -> Timestamp {
    let at = now
        .as_milliseconds_since_epoch()
        .saturating_add(millis_from_secs(ttl_secs));
    Timestamp::from_milliseconds_since_epoch(at).unwrap_or(now)
}

/// `ttl_secs` as milliseconds, saturating at [`i64::MAX`] — the wire form the session's idle window
/// and expiries are computed in.
fn millis_from_secs(ttl_secs: u64) -> i64 {
    i64::try_from(ttl_secs.saturating_mul(1000)).unwrap_or(i64::MAX)
}

/// The earlier of two instants — so the first idle boundary never lands past the absolute cap.
fn min_timestamp(a: Timestamp, b: Timestamp) -> Timestamp {
    if a <= b { a } else { b }
}

#[cfg(test)]
mod tests;
