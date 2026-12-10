// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET /admin/settings/wording/till-catalogue`: the till's shipped messages, for the console's
//! wording editor
//! ([ADR-0273](../../../../../docs/adr/0273-a-language-may-ship-ai-drafted-and-hq-corrects-its-wording.md)
//! decision 2).
//!
//! The console ships its own catalogues but not the till's, and HQ corrects the till's words from
//! the console: the editor shows each key's shipped message beside HQ's text, and checks a text's
//! arguments against the English one. The cloud embeds the till's catalogues at build time, as it
//! already embeds its English one to check a `wording.till` write, so the two always agree.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::console::require_permission;
use pos_proto::determinism::ClockSource;

use super::SettingsState;
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::http::Json;

/// The till's catalogues, by language.
const TILL: [(&str, &str); 3] = [
    ("en", include_str!("../../../../../ui/src/i18n/en.json")),
    ("vi", include_str!("../../../../../ui/src/i18n/vi.json")),
    ("ja", include_str!("../../../../../ui/src/i18n/ja.json")),
];

/// The catalogues parsed once. One that does not parse reads as empty; a test proves none is.
static PARSED: LazyLock<BTreeMap<String, BTreeMap<String, String>>> = LazyLock::new(|| {
    TILL.iter()
        .map(|(language, text)| {
            (
                (*language).to_owned(),
                serde_json::from_str(text).unwrap_or_default(),
            )
        })
        .collect()
});

/// The till's shipped messages.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct TillCatalogue {
    /// Each language the till ships, then each message by its key. `en` holds every key.
    languages: BTreeMap<String, BTreeMap<String, String>>,
}

#[utoipa::path(
    get,
    path = "/admin/settings/wording/till-catalogue",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.data.read"))),
    responses(
        (status = 200, body = TillCatalogue, description = "The till's shipped messages by language and key, which the \
                                      console's wording editor shows beside HQ's texts and checks \
                                      a text's arguments against"),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "settings",
)]
/// `GET /admin/settings/wording/till-catalogue` — the till's catalogues, for the wording editor.
pub(super) async fn admin_till_catalogue<St, Rg, Grp, Cfg, A, C>(
    State(state): State<SettingsState<St, Rg, Grp, Cfg, A, C>>,
    headers: HeaderMap,
) -> Response
where
    St: Clone + Send + Sync + 'static,
    Rg: Clone + Send + Sync + 'static,
    Grp: Clone + Send + Sync + 'static,
    Cfg: Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    if let Err(denied) = require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::Read,
    )
    .await
    {
        return denied;
    }
    (
        StatusCode::OK,
        Json(TillCatalogue {
            languages: PARSED.clone(),
        }),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::PARSED;

    #[test]
    fn every_till_catalogue_is_read_and_holds_the_english_keys() {
        let english = PARSED.get("en").map(BTreeMap::len).unwrap_or_default();
        assert!(english > 100, "the English catalogue reads");
        for (language, messages) in PARSED.iter() {
            assert_eq!(messages.len(), english, "{language} holds every key");
        }
    }

    use std::collections::BTreeMap;
}
