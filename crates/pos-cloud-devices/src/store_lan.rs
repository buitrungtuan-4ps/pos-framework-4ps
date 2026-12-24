// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The seam through which activation and a claim hand a store server its store-LAN intermediate
//! ([ADR-0281](../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
//! decision 2).
//!
//! The certificate authority lives in `pos-cloud`, which holds the environment key the root is
//! sealed under; these routes only pass the store server's public key through and return what comes
//! back. An issue that fails answers `None` and the box is activated all the same: it serves HTTP as
//! before and asks again over `/sync`. HTTPS never stands between a store and selling.

use core::future::Future;
use core::pin::Pin;

use pos_proto::ids::{StoreId, TenantId};
use pos_proto::store_lan::StoreLanGrant;

/// A future an issuer answers with: the grant, or `None` when none could be made.
pub type IssueFuture<'a> = Pin<Box<dyn Future<Output = Option<StoreLanGrant>> + Send + 'a>>;

/// Issues a store server's intermediate for the public key it sent.
pub trait StoreLanIssuer: Send + Sync {
    /// The intermediate for `store_id` of `tenant_id`, for `public_key`: the store server's
    /// uncompressed P-256 point, base64 as it came. `None` when the key is not one, the deployment
    /// cannot seal a root (no environment key), or the store is unavailable; the reason is logged.
    fn issue(&self, tenant_id: TenantId, store_id: StoreId, public_key: String) -> IssueFuture<'_>;
}

/// An issuer for a cloud with no store-LAN CA: every answer is `None`.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoStoreLan;

impl StoreLanIssuer for NoStoreLan {
    fn issue(
        &self,
        _tenant_id: TenantId,
        _store_id: StoreId,
        _public_key: String,
    ) -> IssueFuture<'_> {
        Box::pin(async { None })
    }
}

/// Asks `issuer` only when the box sent a key: a box older than the field sends none, and gets
/// nothing new.
pub(crate) async fn issue_if_asked(
    issuer: &dyn StoreLanIssuer,
    tenant_id: TenantId,
    store_id: StoreId,
    public_key: Option<String>,
) -> Option<StoreLanGrant> {
    let public_key = public_key.filter(|key| !key.trim().is_empty())?;
    issuer.issue(tenant_id, store_id, public_key).await
}
