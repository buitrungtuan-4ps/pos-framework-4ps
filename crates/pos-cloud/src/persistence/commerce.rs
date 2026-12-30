// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Campaigns, reason codes, connections and vouchers.

use pos_cloud_config::persistence::{create_outcome, update_outcome};
use pos_proto::campaign::PublishedCampaign;
use pos_proto::ids::{CampaignId, ReasonCodeId, TenantId};
use store_postgres::{
    CampaignRow, ConnectionRow, NewVoucherRow, PostgresCampaigns, PostgresConnections,
    PostgresReasonCodes, PostgresVouchers, ReasonCodeRow, VoucherRow,
};

use crate::campaigns::{CampaignStore, CampaignStoreError};
use crate::connections::{Connection, ConnectionStore, ConnectionStoreError};
use crate::paging::{Page, PageRequest};
use crate::reason_codes::{ReasonCodeStore, ReasonCodeStoreError};
use crate::version::{CreateOutcome, UpdateOutcome, Version, Versioned};
use crate::vouchers::{NewVoucher, VoucherRecord, VoucherStatus, VoucherStore, VoucherStoreError};

impl CampaignStore for PostgresCampaigns {
    async fn list_campaigns(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<PublishedCampaign>>, CampaignStoreError> {
        let rows = self
            .fetch(&tenant_id.to_string())
            .await
            .map_err(|error| CampaignStoreError::new(error.to_string()))?;
        rows.iter().map(versioned_campaign).collect()
    }

    async fn get_campaign(
        &self,
        tenant_id: TenantId,
        campaign_id: CampaignId,
    ) -> Result<Option<Versioned<PublishedCampaign>>, CampaignStoreError> {
        let row = self
            .fetch_one(&tenant_id.to_string(), &campaign_id.to_string())
            .await
            .map_err(|error| CampaignStoreError::new(error.to_string()))?;
        row.as_ref().map(versioned_campaign).transpose()
    }

    async fn create_campaign(
        &self,
        tenant_id: TenantId,
        campaign: &PublishedCampaign,
    ) -> Result<CreateOutcome, CampaignStoreError> {
        let json = serde_json::to_string(campaign).map_err(|error| {
            CampaignStoreError::new(format!("could not serialize a campaign: {error}"))
        })?;
        self.insert(&tenant_id.to_string(), &campaign.id.to_string(), &json)
            .await
            .map(create_outcome)
            .map_err(|error| CampaignStoreError::new(error.to_string()))
    }

    async fn update_campaign(
        &self,
        tenant_id: TenantId,
        campaign: &PublishedCampaign,
        expected: &Version,
    ) -> Result<UpdateOutcome, CampaignStoreError> {
        let json = serde_json::to_string(campaign).map_err(|error| {
            CampaignStoreError::new(format!("could not serialize a campaign: {error}"))
        })?;
        self.update_at(
            &tenant_id.to_string(),
            &campaign.id.to_string(),
            &json,
            expected.as_str(),
        )
        .await
        .map(update_outcome)
        .map_err(|error| CampaignStoreError::new(error.to_string()))
    }

    async fn delete_campaign(
        &self,
        tenant_id: TenantId,
        campaign_id: CampaignId,
    ) -> Result<(), CampaignStoreError> {
        self.delete(&tenant_id.to_string(), &campaign_id.to_string())
            .await
            .map_err(|error| CampaignStoreError::new(error.to_string()))
    }
}

/// Decodes one stored campaign document, failing loudly on JSON this cloud wrote that no longer
/// parses — that is store corruption, not an absence.
fn decode_campaign(json: &str) -> Result<PublishedCampaign, CampaignStoreError> {
    serde_json::from_str(json).map_err(|error| {
        CampaignStoreError::new(format!("a stored campaign is not valid: {error}"))
    })
}

/// One stored campaign row as the seam returns it: the decoded campaign paired with the version the
/// read saw, which is the token [`CampaignStore::update_campaign`] demands back (ADR-0095).
fn versioned_campaign(
    row: &CampaignRow,
) -> Result<Versioned<PublishedCampaign>, CampaignStoreError> {
    Ok(Versioned::new(
        decode_campaign(&row.campaign_json)?,
        Version::new(row.version.clone()),
    ))
}

/// Decodes one stored reason-code document into the wire record it is.
fn decode_reason_code(
    json: &str,
) -> Result<pos_proto::reason_codes::PublishedReasonCode, ReasonCodeStoreError> {
    serde_json::from_str(json).map_err(|error| {
        ReasonCodeStoreError::new(format!(
            "a stored reason code could not be decoded: {error}"
        ))
    })
}

/// Pairs a stored reason-code row with the version the read saw and the instant it was written.
fn versioned_reason_code(
    row: &ReasonCodeRow,
) -> Result<Versioned<pos_proto::reason_codes::PublishedReasonCode>, ReasonCodeStoreError> {
    Ok(Versioned::edited(
        decode_reason_code(&row.doc_json)?,
        Version::new(row.version.clone()),
        row.updated_at_ms,
    ))
}

impl ReasonCodeStore for PostgresReasonCodes {
    async fn list(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<pos_proto::reason_codes::PublishedReasonCode>>, ReasonCodeStoreError>
    {
        let rows = self
            .fetch(&tenant_id.to_string())
            .await
            .map_err(|error| ReasonCodeStoreError::new(error.to_string()))?;
        rows.iter().map(versioned_reason_code).collect()
    }

    async fn get(
        &self,
        tenant_id: TenantId,
        reason_code_id: ReasonCodeId,
    ) -> Result<Option<Versioned<pos_proto::reason_codes::PublishedReasonCode>>, ReasonCodeStoreError>
    {
        let row = self
            .fetch_one(&tenant_id.to_string(), &reason_code_id.to_string())
            .await
            .map_err(|error| ReasonCodeStoreError::new(error.to_string()))?;
        row.as_ref().map(versioned_reason_code).transpose()
    }

    async fn create(
        &self,
        tenant_id: TenantId,
        reason_code: &pos_proto::reason_codes::PublishedReasonCode,
    ) -> Result<CreateOutcome, ReasonCodeStoreError> {
        let json = serde_json::to_string(reason_code).map_err(|error| {
            ReasonCodeStoreError::new(format!("could not serialize a reason code: {error}"))
        })?;
        self.insert(&tenant_id.to_string(), &reason_code.id.to_string(), &json)
            .await
            .map(create_outcome)
            .map_err(|error| ReasonCodeStoreError::new(error.to_string()))
    }

    async fn update(
        &self,
        tenant_id: TenantId,
        reason_code: &pos_proto::reason_codes::PublishedReasonCode,
        expected: &Version,
    ) -> Result<UpdateOutcome, ReasonCodeStoreError> {
        let json = serde_json::to_string(reason_code).map_err(|error| {
            ReasonCodeStoreError::new(format!("could not serialize a reason code: {error}"))
        })?;
        self.update_at(
            &tenant_id.to_string(),
            &reason_code.id.to_string(),
            &json,
            expected.as_str(),
        )
        .await
        .map(update_outcome)
        .map_err(|error| ReasonCodeStoreError::new(error.to_string()))
    }

    async fn delete(
        &self,
        tenant_id: TenantId,
        reason_code_id: ReasonCodeId,
    ) -> Result<(), ReasonCodeStoreError> {
        self.delete(&tenant_id.to_string(), &reason_code_id.to_string())
            .await
            .map_err(|error| ReasonCodeStoreError::new(error.to_string()))
    }
}

/// Pairs a stored connection row with the version the read saw and the instant it was written.
fn versioned_connection(
    row: &ConnectionRow,
) -> Result<Versioned<Connection>, ConnectionStoreError> {
    let connection = serde_json::from_str(&row.doc_json).map_err(|error| {
        ConnectionStoreError::new(format!("a stored connection could not be decoded: {error}"))
    })?;
    Ok(Versioned::edited(
        connection,
        Version::new(row.version.clone()),
        row.updated_at_ms,
    ))
}

/// Serializes a connection for storage. Its secrets are already sealed; nothing here sees a
/// plaintext one.
fn connection_doc(connection: &Connection) -> Result<String, ConnectionStoreError> {
    serde_json::to_string(connection).map_err(|error| {
        ConnectionStoreError::new(format!("could not serialize a connection: {error}"))
    })
}

impl ConnectionStore for PostgresConnections {
    async fn list(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<Connection>>, ConnectionStoreError> {
        let rows = self
            .fetch(&tenant_id.to_string())
            .await
            .map_err(|error| ConnectionStoreError::new(error.to_string()))?;
        rows.iter().map(versioned_connection).collect()
    }

    async fn get(
        &self,
        tenant_id: TenantId,
        connection_id: &str,
    ) -> Result<Option<Versioned<Connection>>, ConnectionStoreError> {
        let row = self
            .fetch_one(&tenant_id.to_string(), connection_id)
            .await
            .map_err(|error| ConnectionStoreError::new(error.to_string()))?;
        row.as_ref().map(versioned_connection).transpose()
    }

    async fn create(
        &self,
        tenant_id: TenantId,
        connection: &Connection,
    ) -> Result<CreateOutcome, ConnectionStoreError> {
        let json = connection_doc(connection)?;
        self.insert(&tenant_id.to_string(), &connection.connection_id, &json)
            .await
            .map(create_outcome)
            .map_err(|error| ConnectionStoreError::new(error.to_string()))
    }

    async fn update(
        &self,
        tenant_id: TenantId,
        connection: &Connection,
        expected: &Version,
    ) -> Result<UpdateOutcome, ConnectionStoreError> {
        let json = connection_doc(connection)?;
        self.update_at(
            &tenant_id.to_string(),
            &connection.connection_id,
            &json,
            expected.as_str(),
        )
        .await
        .map(update_outcome)
        .map_err(|error| ConnectionStoreError::new(error.to_string()))
    }

    async fn delete(
        &self,
        tenant_id: TenantId,
        connection_id: &str,
    ) -> Result<(), ConnectionStoreError> {
        PostgresConnections::delete(self, &tenant_id.to_string(), connection_id)
            .await
            .map_err(|error| ConnectionStoreError::new(error.to_string()))
    }
}

impl VoucherStore for PostgresVouchers {
    async fn insert_batch(
        &self,
        tenant_id: TenantId,
        vouchers: &[NewVoucher],
    ) -> Result<(), VoucherStoreError> {
        // Own the id/code strings for the duration of the call; the adapter's row type borrows them.
        let owned: Vec<(String, String, String)> = vouchers
            .iter()
            .map(|voucher| {
                (
                    voucher.voucher_id.to_string(),
                    voucher.campaign_id.to_string(),
                    voucher.code.clone(),
                )
            })
            .collect();
        let rows: Vec<NewVoucherRow<'_>> = owned
            .iter()
            .map(|(voucher_id, campaign_id, code)| NewVoucherRow {
                voucher_id,
                campaign_id,
                code,
            })
            .collect();
        self.insert_batch(&tenant_id.to_string(), &rows)
            .await
            .map_err(|error| VoucherStoreError::new(error.to_string()))
    }

    async fn list_by_campaign(
        &self,
        tenant_id: TenantId,
        campaign_id: CampaignId,
    ) -> Result<Vec<VoucherRecord>, VoucherStoreError> {
        let rows = self
            .list_by_campaign(&tenant_id.to_string(), &campaign_id.to_string())
            .await
            .map_err(|error| VoucherStoreError::new(error.to_string()))?;
        Ok(rows.into_iter().map(voucher_record).collect())
    }

    async fn list_by_campaign_page(
        &self,
        tenant_id: TenantId,
        campaign_id: CampaignId,
        page: PageRequest,
    ) -> Result<Page<VoucherRecord>, VoucherStoreError> {
        // `PageRequest` guarantees the values are in range (`1..=MAX_PAGE_LIMIT`, offset within
        // `MAX_PAGE_OFFSET`), so widening `u32` into the `i64` the SQL binds cannot lose or
        // sign-flip anything. That guarantee is why the adapter takes bare integers and does not
        // re-check them.
        let (rows, total) = self
            .list_by_campaign_page(
                &tenant_id.to_string(),
                &campaign_id.to_string(),
                i64::from(page.limit()),
                i64::from(page.offset()),
            )
            .await
            .map_err(|error| VoucherStoreError::new(error.to_string()))?;
        Ok(Page::new(
            rows.into_iter().map(voucher_record).collect(),
            u32::try_from(total).unwrap_or(u32::MAX),
        ))
    }
}

/// Rehydrates one stored voucher row into the seam's record.
///
/// Shared by the paged and unpaged reads: a `status` token that decoded differently on one of them
/// would show an operator a live code as void on page two and active on the flyer run.
fn voucher_record(row: VoucherRow) -> VoucherRecord {
    VoucherRecord {
        voucher_id: row.voucher_id,
        campaign_id: row.campaign_id,
        code: row.code,
        status: VoucherStatus::from_wire(&row.status),
        created_at_ms: row.created_at_ms,
    }
}
