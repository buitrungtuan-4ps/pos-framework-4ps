// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory media store.

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::Request;
use pos_cloud::media::{
    MediaId, MediaStore, MediaStoreError, MediaSummary, NewMediaAsset, Rendition,
};
use pos_cloud::paging::{Page, PageRequest};
use pos_proto::ids::TenantId;

/// An in-memory `MediaStore` for the route tests (ADR-0075), tenant-scoped like the real adapter.
#[derive(Clone, Default)]
pub(crate) struct FakeMedia {
    assets: Arc<Mutex<Vec<NewMediaAsset>>>,
}

impl MediaStore for FakeMedia {
    async fn put(&self, asset: &NewMediaAsset) -> Result<(), MediaStoreError> {
        self.assets.lock().expect("lock").push(asset.clone());
        Ok(())
    }

    async fn get(
        &self,
        tenant_id: TenantId,
        media_id: MediaId,
        rendition: Rendition,
    ) -> Result<Option<Vec<u8>>, MediaStoreError> {
        Ok(self
            .assets
            .lock()
            .expect("lock")
            .iter()
            .find(|asset| asset.tenant_id == tenant_id && asset.media_id == media_id)
            .map(|asset| match rendition {
                Rendition::Thumbnail => asset.thumbnail.clone(),
                Rendition::Detail => asset.detail.clone(),
            }))
    }

    async fn list(&self, tenant_id: TenantId) -> Result<Vec<MediaSummary>, MediaStoreError> {
        Ok(self.summaries(tenant_id))
    }

    async fn list_page(
        &self,
        tenant_id: TenantId,
        page: PageRequest,
    ) -> Result<Page<MediaSummary>, MediaStoreError> {
        let matching = self.summaries(tenant_id);
        let total = u32::try_from(matching.len()).unwrap_or(u32::MAX);
        let items = matching
            .into_iter()
            .skip(page.offset() as usize)
            .take(page.limit() as usize)
            .collect();
        Ok(Page::new(items, total))
    }

    async fn delete(
        &self,
        tenant_id: TenantId,
        media_id: MediaId,
    ) -> Result<bool, MediaStoreError> {
        let mut assets = self.assets.lock().expect("lock");
        let before = assets.len();
        assets.retain(|asset| !(asset.tenant_id == tenant_id && asset.media_id == media_id));
        Ok(assets.len() < before)
    }
}

impl FakeMedia {
    /// The tenant's assets as summaries, in insertion order.
    ///
    /// Shared by both reads so the paged one cannot filter differently from the unpaged one.
    fn summaries(&self, tenant_id: TenantId) -> Vec<MediaSummary> {
        self.assets
            .lock()
            .expect("lock")
            .iter()
            .filter(|asset| asset.tenant_id == tenant_id)
            .map(|asset| MediaSummary {
                media_id: asset.media_id,
                content_type: asset.content_type.clone(),
                detail_bytes: asset.detail.len(),
                created_at_ms: 0,
            })
            .collect()
    }
}

/// A raw-binary POST (an image upload) carrying a `Cookie` header.
pub(crate) fn post_bytes_with_cookie(
    uri: &str,
    bytes: Vec<u8>,
    content_type: &str,
    cookie: &str,
) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", content_type)
        .header("cookie", cookie)
        .body(Body::from(bytes))
        .expect("build the request")
}
