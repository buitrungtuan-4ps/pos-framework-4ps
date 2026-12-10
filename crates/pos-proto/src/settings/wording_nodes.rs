// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The register's entries for the `wording` node
//! ([ADR-0273](../../../../docs/adr/0273-a-language-may-ship-ai-drafted-and-hq-corrects-its-wording.md)).

use crate::wording::{MAX_LANGUAGES, PublishedWording};

use super::{NEXT_RELEASE, STORE_WIDE, Setting, SettingShape, TENANT_ONLY};

/// The settings on the `wording` node, in the register's order.
pub(super) fn wording_settings() -> Vec<Setting> {
    vec![
        Setting {
            node: PublishedWording::NODE,
            field: "till",
            shape: SettingShape::Wording,
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "HQ's corrections to the till's words, by language and message key: each \
                      text replaces the shipped catalogue's message on the till, and deleting it \
                      restores the next scope's text, else the catalogue. A store runs, for each \
                      language and key, the most specific scope's text. The till ignores a text \
                      for a key it lacks or whose arguments no longer match its English message. \
                      Receipts and tax invoices are worded by the country pack and are not \
                      reached.",
        },
        Setting {
            node: PublishedWording::NODE,
            field: "console",
            shape: SettingShape::Wording,
            scopes: TENANT_ONLY,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "HQ's corrections to the console's words, by language and message key, for \
                      the whole tenant. The notice a person confirms for a setting value and the \
                      AI-draft label cannot be overridden.",
        },
        Setting {
            node: PublishedWording::NODE,
            field: "reviewed_languages",
            shape: SettingShape::LanguageList { max: MAX_LANGUAGES },
            scopes: TENANT_ONLY,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "The AI-drafted languages HQ has marked reviewed: the till's and the \
                      console's language pickers stop labelling them as an AI translation for \
                      this tenant.",
        },
    ]
}
