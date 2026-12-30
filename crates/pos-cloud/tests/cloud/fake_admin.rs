// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory console sign-in: admins, sessions, invites and recovery codes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pos_cloud::auth::SuperAdminCredential;
use pos_cloud::auth::admin::{
    AdminCredential, AdminInvite, AdminLogin, AdminRole, AdminStatus, AdminStore, AdminStoreError,
    AdminUser, IMPLICIT_OWNER_EMAIL, IMPLICIT_OWNER_ID, LiveSession, NewAdminInvite,
    NewAdminSession, NewAdminUser, NewRecoveryCode, SessionSummary,
};
use pos_cloud::auth::password::hash_password;
use pos_cloud::auth::totp::{DIGITS, TotpSecret, code_at};
use pos_proto::time::Timestamp;

use crate::{ADMIN_PASSWORD, ADMIN_TOTP_SEED, NOW_UNIX_SECS, SALT};

/// The super-admin store the `/admin` login and session guard consult, keyed to the one super-admin.
/// A stored session row, keyed in the table by `SHA-256(token)`: its sliding expiry, the absolute cap
/// and idle window that drive the slide, the id of the admin it belongs to (`None` for a legacy
/// session), and the client details captured for the admin's own session list.
#[derive(Clone)]
pub(crate) struct SessionRow {
    created_at: Timestamp,
    expires_at: Timestamp,
    absolute_expires_at: Option<Timestamp>,
    idle_ttl_ms: Option<i64>,
    admin_id: Option<String>,
    ip: Option<String>,
    user_agent: Option<String>,
}

pub(crate) type SessionRows = HashMap<[u8; 32], SessionRow>;

/// A stored invitation row in the integration fake, keyed for acceptance by its token hash.
#[derive(Clone)]
pub(crate) struct StoredInvite {
    pub(crate) id: String,
    pub(crate) email: String,
    pub(crate) name: String,
    pub(crate) role: AdminRole,
    pub(crate) invited_by: String,
    pub(crate) token_hash: [u8; 32],
    pub(crate) expires_at: Timestamp,
    pub(crate) accepted: bool,
}

/// A stored recovery code in the integration fake: its hash and whether it has been spent.
#[derive(Clone)]
pub(crate) struct StoredRecoveryCode {
    code_hash: [u8; 32],
    used: bool,
}

/// `credentials` is each admin's own password hash and TOTP secret — the `admin_users` columns that
/// [ADR-0119](../../../docs/adr/0119-each-admin-signs-in-as-themselves.md) makes sign-in read.
/// `credential`/`last_used_totp_step` are the legacy single `super_admin` row, still on the seam.
#[derive(Clone, Default)]
pub(crate) struct FakeAdmin {
    credential: Arc<Mutex<Option<SuperAdminCredential>>>,
    last_used_totp_step: Arc<Mutex<Option<u64>>>,
    sessions: Arc<Mutex<SessionRows>>,
    admin_users: Arc<Mutex<Vec<AdminUser>>>,
    credentials: Arc<Mutex<HashMap<String, AdminCredential>>>,
    pub(crate) invites: Arc<Mutex<Vec<StoredInvite>>>,
    recovery_codes: Arc<Mutex<HashMap<String, Vec<StoredRecoveryCode>>>>,
}

impl FakeAdmin {
    /// An installation with one enrolled admin holding `credential` — the migrated/implicit owner,
    /// which is the shape every real installation has today.
    fn provisioned(credential: SuperAdminCredential) -> Self {
        Self::provisioned_as(IMPLICIT_OWNER_ID, IMPLICIT_OWNER_EMAIL, credential)
    }

    /// The same, but with the one admin under a named id and address — for the tests that assert on
    /// *which* admin a route resolved to, and which therefore cannot use the placeholder identity.
    fn provisioned_as(id: &str, email: &str, credential: SuperAdminCredential) -> Self {
        Self {
            credential: Arc::new(Mutex::new(Some(credential.clone()))),
            admin_users: Arc::new(Mutex::new(vec![AdminUser {
                id: id.to_owned(),
                email: email.to_owned(),
                name: "Owner".to_owned(),
                role: AdminRole::Owner,
                status: AdminStatus::Active,
            }])),
            credentials: Arc::new(Mutex::new(HashMap::from([(
                id.to_owned(),
                AdminCredential {
                    credential,
                    last_used_totp_step: None,
                },
            )]))),
            ..Self::default()
        }
    }
}

impl AdminStore for FakeAdmin {
    async fn load_credential(&self) -> Result<Option<AdminCredential>, AdminStoreError> {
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

    async fn rotate_totp_secret(&self, secret: Vec<u8>) -> Result<(), AdminStoreError> {
        let mut slot = self.credential.lock().expect("lock");
        if let Some(credential) = slot.take() {
            *slot = Some(credential.with_totp(TotpSecret::new(secret)));
        }
        *self.last_used_totp_step.lock().expect("lock") = None;
        Ok(())
    }

    async fn store_recovery_codes(
        &self,
        admin_id: &str,
        codes: Vec<NewRecoveryCode>,
    ) -> Result<(), AdminStoreError> {
        let rows = codes
            .into_iter()
            .map(|code| StoredRecoveryCode {
                code_hash: code.code_hash,
                used: false,
            })
            .collect();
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
        let mut map = self.recovery_codes.lock().expect("lock");
        let Some(rows) = map.get_mut(admin_id) else {
            return Ok(false);
        };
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
        let map = self.recovery_codes.lock().expect("lock");
        let unused = map
            .get(admin_id)
            .map_or(0, |rows| rows.iter().filter(|row| !row.used).count());
        Ok(u64::try_from(unused).unwrap_or(u64::MAX))
    }

    async fn record_totp_step(&self, step: u64) -> Result<(), AdminStoreError> {
        let mut last = self.last_used_totp_step.lock().expect("lock");
        if last.is_none_or(|current| step > current) {
            *last = Some(step);
        }
        Ok(())
    }

    async fn create_session(&self, session: NewAdminSession) -> Result<(), AdminStoreError> {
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
        // A pure read — no sliding, as the poll's SQL is.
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
    ) -> Result<Option<LiveSession>, AdminStoreError> {
        let mut sessions = self.sessions.lock().expect("lock");
        let Some(row) = sessions
            .get_mut(&token_hash)
            .filter(|row| row.expires_at > now)
        else {
            return Ok(None);
        };
        // Slide the idle TTL up to the absolute cap, as the guard's SQL does; a legacy row is left as
        // it is.
        if let (Some(cap), Some(idle_ms)) = (row.absolute_expires_at, row.idle_ttl_ms) {
            let slid = Timestamp::from_milliseconds_since_epoch(
                now.as_milliseconds_since_epoch().saturating_add(idle_ms),
            )
            .unwrap_or(now);
            row.expires_at = if slid <= cap { slid } else { cap };
        }
        Ok(Some(LiveSession {
            admin_id: row.admin_id.clone(),
        }))
    }

    async fn revoke_session(&self, token_hash: [u8; 32]) -> Result<(), AdminStoreError> {
        self.sessions.lock().expect("lock").remove(&token_hash);
        Ok(())
    }

    async fn list_admin_sessions(
        &self,
        admin_id: &str,
        now: Timestamp,
    ) -> Result<Vec<SessionSummary>, AdminStoreError> {
        let mut summaries: Vec<SessionSummary> = self
            .sessions
            .lock()
            .expect("lock")
            .iter()
            .filter(|(_, row)| row.admin_id.as_deref() == Some(admin_id) && row.expires_at > now)
            .map(|(token_hash, row)| SessionSummary {
                token_hash: *token_hash,
                ip: row.ip.clone(),
                user_agent: row.user_agent.clone(),
                created_at: row.created_at,
                expires_at: row.expires_at,
            })
            .collect();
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
        let mut sessions = self.sessions.lock().expect("lock");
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
        let mut sessions = self.sessions.lock().expect("lock");
        let before = sessions.len();
        sessions.retain(|token_hash, row| {
            row.admin_id.as_deref() != Some(admin_id) || *token_hash == except_token_hash
        });
        Ok(u64::try_from(before - sessions.len()).unwrap_or(u64::MAX))
    }

    async fn create_admin_user(&self, user: NewAdminUser) -> Result<bool, AdminStoreError> {
        let mut users = self.admin_users.lock().expect("lock");
        if users
            .iter()
            .any(|existing| existing.email.eq_ignore_ascii_case(&user.email))
        {
            return Ok(false);
        }
        // The credential lands with the identity, as the single `admin_users` INSERT writes it —
        // which is what lets the new admin sign in at all (ADR-0119).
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
        if let Some(stored) = self.credentials.lock().expect("lock").get_mut(admin_id) {
            // Forward only, as the `IS NULL OR < $2` guard makes the real UPDATE.
            if stored.last_used_totp_step.is_none_or(|seen| step > seen) {
                stored.last_used_totp_step = Some(step);
            }
        }
        Ok(())
    }

    async fn rotate_admin_totp_secret(
        &self,
        admin_id: &str,
        secret: Vec<u8>,
    ) -> Result<(), AdminStoreError> {
        if let Some(stored) = self.credentials.lock().expect("lock").get_mut(admin_id) {
            stored.credential = stored.credential.clone().with_totp(TotpSecret::new(secret));
            stored.last_used_totp_step = None;
        }
        Ok(())
    }

    async fn list_admin_users(&self) -> Result<Vec<AdminUser>, AdminStoreError> {
        Ok(self.admin_users.lock().expect("lock").clone())
    }

    async fn get_admin_user(&self, id: &str) -> Result<Option<AdminUser>, AdminStoreError> {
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
        Ok(self
            .invites
            .lock()
            .expect("lock")
            .iter()
            .find(|invite| {
                invite.token_hash == token_hash && !invite.accepted && invite.expires_at > now
            })
            .map(fake_invite_to_domain))
    }

    async fn mark_invite_accepted(
        &self,
        id: &str,
        _accepted_at: Timestamp,
    ) -> Result<bool, AdminStoreError> {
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
        Ok(self
            .invites
            .lock()
            .expect("lock")
            .iter()
            .filter(|invite| !invite.accepted && invite.expires_at > now)
            .map(fake_invite_to_domain)
            .collect())
    }

    async fn revoke_invite(&self, id: &str) -> Result<bool, AdminStoreError> {
        let mut invites = self.invites.lock().expect("lock");
        let before = invites.len();
        invites.retain(|invite| invite.id != id || invite.accepted);
        Ok(invites.len() != before)
    }
}

/// Projects a stored fake invite into the domain [`AdminInvite`] (no token crosses the boundary).
pub(crate) fn fake_invite_to_domain(invite: &StoredInvite) -> AdminInvite {
    AdminInvite {
        id: invite.id.clone(),
        email: invite.email.clone(),
        name: invite.name.clone(),
        role: invite.role,
        invited_by: invite.invited_by.clone(),
        accepted: invite.accepted,
    }
}

/// A super-admin provisioned with a known password and TOTP seed, for the login tests.
pub(crate) fn provisioned_admin() -> FakeAdmin {
    FakeAdmin::provisioned(admin_credential())
}

/// The same, under a named id and address — for the routes that report *which* admin acted, whose
/// assertions would otherwise read the synthetic placeholder identity.
pub(crate) fn provisioned_admin_as(id: &str, email: &str) -> FakeAdmin {
    FakeAdmin::provisioned_as(id, email, admin_credential())
}

/// The shared test credential: `ADMIN_PASSWORD` hashed under a fixed salt, and `ADMIN_TOTP_SEED`.
pub(crate) fn admin_credential() -> SuperAdminCredential {
    let phc = hash_password(ADMIN_PASSWORD, SALT).expect("hash");
    SuperAdminCredential::new(phc, TotpSecret::new(ADMIN_TOTP_SEED.to_vec()))
}

/// The current valid TOTP code for the provisioned admin at `clock()`'s instant.
pub(crate) fn admin_totp_code() -> String {
    code_at(
        &TotpSecret::new(ADMIN_TOTP_SEED.to_vec()),
        NOW_UNIX_SECS,
        DIGITS,
    )
}
