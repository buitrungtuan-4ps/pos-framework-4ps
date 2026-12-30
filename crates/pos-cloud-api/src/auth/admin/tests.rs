// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

/// A fixed 16-byte salt, so a hashed fixture is deterministic. Tests only.
const SALT: &[u8] = b"a-fixed-test-slt";

mod accounts;
mod recovery_and_invites;
mod sessions;
mod sign_in;

use std::collections::HashMap;
use std::sync::Mutex;

use axum::http::header::COOKIE;
use axum::http::{HeaderMap, HeaderValue};

use pos_fakes::FakeClock;
use pos_proto::time::Timestamp;

use super::{
    AdminCredential, AdminInvite, AdminLogin, AdminRole, AdminStatus, AdminStore, AdminStoreError,
    AdminUser, IMPLICIT_OWNER_EMAIL, IMPLICIT_OWNER_ID, LoginRequest, NewAdminInvite,
    NewAdminSession, NewAdminUser, NewRecoveryCode, SessionMint, hash_recovery_code,
};
use crate::auth::SuperAdminCredential;
use crate::auth::password::hash_password;
use crate::auth::session::COOKIE_NAME;
use crate::auth::totp::{DIGITS, TotpSecret, code_at};

/// A fixed instant well past the epoch, so an issued session (with a positive TTL) is live.
const NOW_MS: i64 = 1_700_000_000_000;
/// The obviously-fake TOTP seed shared by the tests; never real key material.
const TOTP_SEED: &[u8] = b"12345678901234567890123456789012";
/// The one-hour session TTL the tests issue against.
const TTL: u64 = 3600;

fn clock() -> FakeClock {
    FakeClock::new(Timestamp::from_milliseconds_since_epoch(NOW_MS).expect("valid"))
}

fn provisioned_credential() -> SuperAdminCredential {
    let phc = hash_password("a-strong-passphrase", SALT).expect("hash");
    SuperAdminCredential::new(phc, TotpSecret::new(TOTP_SEED.to_vec()))
}

/// The current valid code for the shared seed at `NOW_MS`.
fn current_code() -> String {
    code_at(
        &TotpSecret::new(TOTP_SEED.to_vec()),
        u64::try_from(NOW_MS).expect("positive") / 1000,
        DIGITS,
    )
}

/// A sign-in request that omits the email — the shape a one-admin installation sends, and the
/// one ADR-0119 keeps working so an upgrade locks nobody out.
fn request(password: &str, totp_code: &str) -> LoginRequest {
    LoginRequest {
        email: None,
        password: password.to_owned(),
        totp_code: totp_code.to_owned(),
        recovery_code: None,
    }
}

/// A login request presenting a recovery code in place of a TOTP code.
fn recovery_request(password: &str, recovery_code: &str) -> LoginRequest {
    LoginRequest {
        email: None,
        password: password.to_owned(),
        totp_code: String::new(),
        recovery_code: Some(recovery_code.to_owned()),
    }
}

fn cookie_header(token: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        COOKIE,
        HeaderValue::from_str(&format!("{COOKIE_NAME}={token}")).expect("valid header"),
    );
    headers
}

/// A session-mint with the idle window equal to the absolute cap (both `TTL`) and no client
/// details — the fixed-TTL shape the pre-slice-4 tests expect, so a session neither slides beyond
/// nor short of `TTL`.
fn mint(token: &str) -> SessionMint<'_> {
    SessionMint {
        token,
        idle_ttl_secs: TTL,
        absolute_ttl_secs: TTL,
        ip: None,
        user_agent: None,
    }
}

/// A stored session row, keyed in the table by `SHA-256(token)`: its sliding expiry, the absolute
/// cap and idle window that drive the slide, the id of the admin it belongs to (`None` for a
/// legacy session), and the client details captured for the admin's own session list.
#[derive(Clone)]
struct SessionRow {
    created_at: Timestamp,
    expires_at: Timestamp,
    absolute_expires_at: Option<Timestamp>,
    idle_ttl_ms: Option<i64>,
    admin_id: Option<String>,
    ip: Option<String>,
    user_agent: Option<String>,
}

type SessionRows = HashMap<[u8; 32], SessionRow>;

/// A stored invitation row in the fake, keyed for acceptance by its token hash.
#[derive(Clone)]
struct StoredInvite {
    id: String,
    email: String,
    name: String,
    role: AdminRole,
    invited_by: String,
    token_hash: [u8; 32],
    expires_at: Timestamp,
    accepted: bool,
}

/// A stored recovery code in the fake: its hash and whether it has been spent.
#[derive(Clone)]
struct StoredRecoveryCode {
    code_hash: [u8; 32],
    used: bool,
}

/// An in-memory admin store: the legacy single credential, the multi-admin `admin_users` table
/// **with each admin's own credential** (the columns the table has always carried, which
/// [ADR-0119](../../../../../docs/adr/0119-each-admin-signs-in-as-themselves.md) makes login read), an
/// invitations table, a session table, per-admin recovery codes, and a down switch.
///
/// `credentials` is keyed by admin id and is what sign-in authenticates against;
/// `credential`/`last_used_totp_step` are the legacy `super_admin` row, still on the seam and no
/// longer read by login.
#[derive(Default)]
struct FakeAdmin {
    credential: Mutex<Option<SuperAdminCredential>>,
    last_used_totp_step: Mutex<Option<u64>>,
    sessions: Mutex<SessionRows>,
    admin_users: Mutex<Vec<AdminUser>>,
    credentials: Mutex<HashMap<String, AdminCredential>>,
    invites: Mutex<Vec<StoredInvite>>,
    recovery_codes: Mutex<HashMap<String, Vec<StoredRecoveryCode>>>,
    down: bool,
}

impl FakeAdmin {
    /// An installation with one enrolled admin — the shape every real installation has today:
    /// the migrated/implicit owner, holding the shared test credential, plus the legacy
    /// `super_admin` row the migration carried it over from.
    fn provisioned() -> Self {
        Self::with_admins(&[(IMPLICIT_OWNER_ID, IMPLICIT_OWNER_EMAIL, AdminRole::Owner)])
    }

    /// An installation with the named admins, each holding the shared test credential — so a
    /// two-admin store can be built without every test restating the seeding.
    fn with_admins(admins: &[(&str, &str, AdminRole)]) -> Self {
        let users = admins
            .iter()
            .map(|&(id, email, role)| AdminUser {
                id: id.to_owned(),
                email: email.to_owned(),
                name: "Owner".to_owned(),
                role,
                status: AdminStatus::Active,
            })
            .collect();
        let credentials = admins
            .iter()
            .map(|&(id, _, _)| {
                (
                    id.to_owned(),
                    AdminCredential {
                        credential: provisioned_credential(),
                        last_used_totp_step: None,
                    },
                )
            })
            .collect();
        Self {
            credential: Mutex::new(Some(provisioned_credential())),
            admin_users: Mutex::new(users),
            credentials: Mutex::new(credentials),
            ..Self::default()
        }
    }

    fn unavailable() -> Self {
        Self {
            down: true,
            ..Self::default()
        }
    }

    /// The step the implicit owner's sign-in burned — the per-admin column login writes now.
    fn recorded_step(&self) -> Option<u64> {
        self.recorded_step_for(IMPLICIT_OWNER_ID)
    }

    /// The step `admin_id`'s sign-in burned, or `None` if they have never signed in (or do not
    /// exist). Two admins have separate values, which is the point of the per-admin column.
    fn recorded_step_for(&self, admin_id: &str) -> Option<u64> {
        self.credentials
            .lock()
            .expect("lock")
            .get(admin_id)
            .and_then(|credential| credential.last_used_totp_step)
    }

    /// The step the *legacy* single-row column holds — still on the seam, and no longer written
    /// by sign-in.
    fn recorded_legacy_step(&self) -> Option<u64> {
        *self.last_used_totp_step.lock().expect("lock")
    }
}

impl AdminStore for FakeAdmin {
    async fn load_credential(&self) -> Result<Option<AdminCredential>, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        Ok(self
            .credential
            .lock()
            .expect("lock")
            .clone()
            .map(|credential| AdminCredential {
                credential,
                last_used_totp_step: *self.last_used_totp_step.lock().expect("lock"),
            }))
    }

    async fn provision_credential(
        &self,
        password_phc: String,
        totp_secret: Vec<u8>,
    ) -> Result<bool, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let mut slot = self.credential.lock().expect("lock");
        if slot.is_some() {
            return Ok(false);
        }
        *slot = Some(SuperAdminCredential::new(
            password_phc,
            TotpSecret::new(totp_secret),
        ));
        Ok(true)
    }

    async fn record_totp_step(&self, step: u64) -> Result<(), AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let mut last = self.last_used_totp_step.lock().expect("lock");
        // Monotonic, exactly as the SQL `UPDATE ... WHERE step < $1` is.
        if last.is_none_or(|current| step > current) {
            *last = Some(step);
        }
        Ok(())
    }

    async fn rotate_totp_secret(&self, secret: Vec<u8>) -> Result<(), AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let mut slot = self.credential.lock().expect("lock");
        if let Some(credential) = slot.take() {
            *slot = Some(credential.with_totp(TotpSecret::new(secret)));
        }
        // A fresh secret starts unused, exactly as the SQL resets `last_used_totp_step = NULL`.
        *self.last_used_totp_step.lock().expect("lock") = None;
        Ok(())
    }

    async fn store_recovery_codes(
        &self,
        admin_id: &str,
        codes: Vec<NewRecoveryCode>,
    ) -> Result<(), AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let rows = codes
            .into_iter()
            .map(|code| StoredRecoveryCode {
                code_hash: code.code_hash,
                used: false,
            })
            .collect();
        // Regenerating replaces the whole set, as the SQL delete-then-insert does.
        self.recovery_codes
            .lock()
            .expect("lock")
            .insert(admin_id.to_owned(), rows);
        Ok(())
    }

    async fn consume_recovery_code(
        &self,
        admin_id: &str,
        code_hash: [u8; 32],
        _now: Timestamp,
    ) -> Result<bool, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let mut map = self.recovery_codes.lock().expect("lock");
        let Some(rows) = map.get_mut(admin_id) else {
            return Ok(false);
        };
        // Single-use: the first unused code that matches is spent, as the SQL `WHERE used_at IS
        // NULL` guard is.
        match rows
            .iter_mut()
            .find(|row| !row.used && row.code_hash == code_hash)
        {
            Some(row) => {
                row.used = true;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    async fn count_recovery_codes(&self, admin_id: &str) -> Result<u64, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let map = self.recovery_codes.lock().expect("lock");
        let unused = map
            .get(admin_id)
            .map_or(0, |rows| rows.iter().filter(|row| !row.used).count());
        Ok(u64::try_from(unused).unwrap_or(u64::MAX))
    }

    async fn create_session(&self, session: NewAdminSession) -> Result<(), AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        self.sessions.lock().expect("lock").insert(
            session.token_hash,
            SessionRow {
                created_at: session.created_at,
                expires_at: session.expires_at,
                absolute_expires_at: Some(session.absolute_expires_at),
                idle_ttl_ms: Some(session.idle_ttl_ms),
                admin_id: session.admin_id,
                ip: session.ip,
                user_agent: session.user_agent,
            },
        );
        Ok(())
    }

    async fn session_is_valid(
        &self,
        token_hash: [u8; 32],
        now: Timestamp,
    ) -> Result<bool, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        // A pure read — no sliding, exactly as the SQL `SELECT EXISTS(...)` is.
        Ok(self
            .sessions
            .lock()
            .expect("lock")
            .get(&token_hash)
            .is_some_and(|row| row.expires_at > now))
    }

    async fn session_admin(
        &self,
        token_hash: [u8; 32],
        now: Timestamp,
    ) -> Result<Option<super::LiveSession>, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let mut sessions = self.sessions.lock().expect("lock");
        let Some(row) = sessions
            .get_mut(&token_hash)
            .filter(|row| row.expires_at > now)
        else {
            return Ok(None);
        };
        // Slide the idle TTL up to the absolute cap, exactly as the SQL `UPDATE ... SET expires_at
        // = LEAST(now + idle_ttl_ms, absolute_expires_at)` does; a legacy row (either column
        // `None`) is left untouched.
        if let (Some(cap), Some(idle_ms)) = (row.absolute_expires_at, row.idle_ttl_ms) {
            let slid = Timestamp::from_milliseconds_since_epoch(
                now.as_milliseconds_since_epoch().saturating_add(idle_ms),
            )
            .unwrap_or(now);
            row.expires_at = super::min_timestamp(slid, cap);
        }
        Ok(Some(super::LiveSession {
            admin_id: row.admin_id.clone(),
        }))
    }

    async fn revoke_session(&self, token_hash: [u8; 32]) -> Result<(), AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        self.sessions.lock().expect("lock").remove(&token_hash);
        Ok(())
    }

    async fn list_admin_sessions(
        &self,
        admin_id: &str,
        now: Timestamp,
    ) -> Result<Vec<super::SessionSummary>, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let mut summaries: Vec<super::SessionSummary> = self
            .sessions
            .lock()
            .expect("lock")
            .iter()
            .filter(|(_, row)| row.admin_id.as_deref() == Some(admin_id) && row.expires_at > now)
            .map(|(token_hash, row)| super::SessionSummary {
                token_hash: *token_hash,
                ip: row.ip.clone(),
                user_agent: row.user_agent.clone(),
                created_at: row.created_at,
                expires_at: row.expires_at,
            })
            .collect();
        // Newest first, then by handle — the same total order the SQL `ORDER BY created_at DESC,
        // token_hash` gives.
        summaries.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.token_hash.cmp(&b.token_hash))
        });
        Ok(summaries)
    }

    async fn revoke_admin_session(
        &self,
        admin_id: &str,
        token_hash: [u8; 32],
    ) -> Result<bool, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let mut sessions = self.sessions.lock().expect("lock");
        // Scoped: only a session that both matches and is owned by this admin is removed.
        if sessions
            .get(&token_hash)
            .is_some_and(|row| row.admin_id.as_deref() == Some(admin_id))
        {
            sessions.remove(&token_hash);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    async fn revoke_other_admin_sessions(
        &self,
        admin_id: &str,
        except_token_hash: [u8; 32],
    ) -> Result<u64, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let mut sessions = self.sessions.lock().expect("lock");
        let before = sessions.len();
        sessions.retain(|token_hash, row| {
            row.admin_id.as_deref() != Some(admin_id) || *token_hash == except_token_hash
        });
        Ok(u64::try_from(before - sessions.len()).unwrap_or(u64::MAX))
    }

    async fn create_admin_user(&self, user: NewAdminUser) -> Result<bool, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let mut users = self.admin_users.lock().expect("lock");
        // Case-insensitive uniqueness, exactly as the `lower(email)` unique index enforces.
        if users
            .iter()
            .any(|existing| existing.email.eq_ignore_ascii_case(&user.email))
        {
            return Ok(false);
        }
        // The credential is stored alongside the identity, exactly as the single `admin_users`
        // INSERT does — which is what makes the invited admin able to sign in (ADR-0119).
        self.credentials.lock().expect("lock").insert(
            user.id.clone(),
            AdminCredential {
                credential: SuperAdminCredential::new(
                    user.password_phc,
                    TotpSecret::new(user.totp_secret),
                ),
                last_used_totp_step: None,
            },
        );
        users.push(AdminUser {
            id: user.id,
            email: user.email,
            name: user.name,
            role: user.role,
            status: AdminStatus::Active,
        });
        Ok(true)
    }

    async fn find_admin_login_by_email(
        &self,
        email: &str,
    ) -> Result<Option<AdminLogin>, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let users = self.admin_users.lock().expect("lock");
        let Some(user) = users
            .iter()
            .find(|user| user.email.eq_ignore_ascii_case(email))
        else {
            return Ok(None);
        };
        let credentials = self.credentials.lock().expect("lock");
        Ok(credentials
            .get(&user.id)
            .cloned()
            .map(|credential| AdminLogin {
                user: user.clone(),
                credential,
            }))
    }

    async fn record_admin_totp_step(
        &self,
        admin_id: &str,
        step: u64,
    ) -> Result<(), AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        if let Some(credential) = self.credentials.lock().expect("lock").get_mut(admin_id) {
            // Forward only, as the `IS NULL OR < $2` guard makes the real UPDATE.
            let newest = credential
                .last_used_totp_step
                .map_or(step, |seen| seen.max(step));
            credential.last_used_totp_step = Some(newest);
        }
        Ok(())
    }

    async fn rotate_admin_totp_secret(
        &self,
        admin_id: &str,
        secret: Vec<u8>,
    ) -> Result<(), AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        if let Some(stored) = self.credentials.lock().expect("lock").get_mut(admin_id) {
            stored.credential = stored.credential.clone().with_totp(TotpSecret::new(secret));
            // A fresh secret starts unused, exactly as the SQL resets `last_used_totp_step`.
            stored.last_used_totp_step = None;
        }
        Ok(())
    }

    async fn list_admin_users(&self) -> Result<Vec<AdminUser>, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        Ok(self.admin_users.lock().expect("lock").clone())
    }

    async fn get_admin_user(&self, id: &str) -> Result<Option<AdminUser>, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        Ok(self
            .admin_users
            .lock()
            .expect("lock")
            .iter()
            .find(|user| user.id == id)
            .cloned())
    }

    async fn find_admin_user_by_email(
        &self,
        email: &str,
    ) -> Result<Option<AdminUser>, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        Ok(self
            .admin_users
            .lock()
            .expect("lock")
            .iter()
            .find(|user| user.email.eq_ignore_ascii_case(email))
            .cloned())
    }

    async fn set_admin_user_role(
        &self,
        id: &str,
        role: AdminRole,
    ) -> Result<bool, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let mut users = self.admin_users.lock().expect("lock");
        match users.iter_mut().find(|user| user.id == id) {
            Some(user) => {
                user.role = role;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    async fn set_admin_user_status(
        &self,
        id: &str,
        status: AdminStatus,
    ) -> Result<bool, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let mut users = self.admin_users.lock().expect("lock");
        match users.iter_mut().find(|user| user.id == id) {
            Some(user) => {
                user.status = status;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    async fn count_active_owners(&self) -> Result<u64, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let count = self
            .admin_users
            .lock()
            .expect("lock")
            .iter()
            .filter(|user| user.role == AdminRole::Owner && user.status == AdminStatus::Active)
            .count();
        Ok(u64::try_from(count).unwrap_or(u64::MAX))
    }

    async fn create_invite(&self, invite: NewAdminInvite) -> Result<(), AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        self.invites.lock().expect("lock").push(StoredInvite {
            id: invite.id,
            email: invite.email,
            name: invite.name,
            role: invite.role,
            invited_by: invite.invited_by,
            token_hash: invite.token_hash,
            expires_at: invite.expires_at,
            accepted: false,
        });
        Ok(())
    }

    async fn find_pending_invite_by_token(
        &self,
        token_hash: [u8; 32],
        now: Timestamp,
    ) -> Result<Option<AdminInvite>, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        Ok(self
            .invites
            .lock()
            .expect("lock")
            .iter()
            .find(|invite| {
                invite.token_hash == token_hash && !invite.accepted && invite.expires_at > now
            })
            .map(stored_invite_to_domain))
    }

    async fn mark_invite_accepted(
        &self,
        id: &str,
        _accepted_at: Timestamp,
    ) -> Result<bool, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let mut invites = self.invites.lock().expect("lock");
        match invites
            .iter_mut()
            .find(|invite| invite.id == id && !invite.accepted)
        {
            Some(invite) => {
                invite.accepted = true;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    async fn list_pending_invites(
        &self,
        now: Timestamp,
    ) -> Result<Vec<AdminInvite>, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        Ok(self
            .invites
            .lock()
            .expect("lock")
            .iter()
            .filter(|invite| !invite.accepted && invite.expires_at > now)
            .map(stored_invite_to_domain)
            .collect())
    }

    async fn revoke_invite(&self, id: &str) -> Result<bool, AdminStoreError> {
        if self.down {
            return Err(AdminStoreError::new("down"));
        }
        let mut invites = self.invites.lock().expect("lock");
        let before = invites.len();
        invites.retain(|invite| invite.id != id || invite.accepted);
        Ok(invites.len() != before)
    }
}

/// Projects a stored fake invite into the domain [`AdminInvite`] (no token crosses the boundary).
fn stored_invite_to_domain(invite: &StoredInvite) -> AdminInvite {
    AdminInvite {
        id: invite.id.clone(),
        email: invite.email.clone(),
        name: invite.name.clone(),
        role: invite.role,
        invited_by: invite.invited_by.clone(),
        accepted: invite.accepted,
    }
}

/// A new-admin input with obviously-fake credential material — never real key bytes.
fn new_admin(id: &str, email: &str, name: &str, role: AdminRole) -> NewAdminUser {
    NewAdminUser {
        id: id.to_owned(),
        email: email.to_owned(),
        name: name.to_owned(),
        role,
        password_phc: "$argon2id$not-a-real-hash".to_owned(),
        totp_secret: b"not-a-real-totp-secret".to_vec(),
    }
}

/// A live expiry an hour past `NOW_MS`, so a seeded session is valid at `clock()`.
fn live_expiry() -> Timestamp {
    Timestamp::from_milliseconds_since_epoch(NOW_MS + 3_600_000).expect("valid")
}

/// A recovery code to store: a row id and the hash of `code`.
fn recovery(id: &str, code: &str) -> NewRecoveryCode {
    NewRecoveryCode {
        id: id.to_owned(),
        code_hash: hash_recovery_code(code),
    }
}
