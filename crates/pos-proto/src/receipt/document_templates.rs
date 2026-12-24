// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `receipt.document_templates` setting: named templates a print binding can point at
//! ([ADR-0297](../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)
//! decision 2).
//!
//! Each has a stable `template_id`, the document kind it is for, and the parts of ADR-0207's shape
//! its kind offers. A binding of that kind names it by `template_id`; a binding that names none, and a store
//! with no named template, print as before. `receipt.templates` stays the channel-picked default
//! for guest paper.
//!
//! This release templates the kitchen ticket only, which offers header and footer keys: a template
//! of any other kind is refused until its paper can print one, and the sections, custom fields and
//! person's copies a guest document offers join the shape, additively, with it. The legal body is
//! never a template's.

use serde::{Deserialize, Serialize};

use super::bindings::is_binding_id;
use super::{PrintDocumentKind, ReceiptTemplate, TemplateRefusal, check_template};
use crate::text::TranslationKey;
use crate::wire_enum::Open;

/// The most named templates one value holds.
pub const DOCUMENT_TEMPLATES_MAX: usize = 64;

/// The longest `template_id`, in bytes.
pub const TEMPLATE_ID_MAX: usize = 64;

/// The largest value the cloud writes, in bytes of its JSON.
pub const DOCUMENT_TEMPLATES_BYTES_MAX: usize = 16 * 1024;

/// The document kinds this release can print a named template on. A kitchen ticket takes header
/// and footer keys: it has no optional section, no custom field and no person's copy.
pub const TEMPLATED_KINDS: &[PrintDocumentKind] = &[PrintDocumentKind::KitchenTicket];

/// One named template.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DocumentTemplate {
    /// The template's id within the value: 1 to [`TEMPLATE_ID_MAX`] lowercase letters, digits and
    /// underscores. A binding's `template_id` names it.
    pub template_id: String,
    /// The document it is for. A binding of another kind never prints it.
    pub document_kind: Open<PrintDocumentKind>,
    /// At most [`super::KEYS_MAX`] translation keys, each a line above the document's body, in the
    /// paper's language and then `en`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub header_keys: Vec<TranslationKey>,
    /// At most [`super::KEYS_MAX`] translation keys, each a line below it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub footer_keys: Vec<TranslationKey>,
}

impl DocumentTemplate {
    /// Its lines as a receipt template's, which paper prints alike: header keys above the body,
    /// footer keys below it, nothing else.
    #[must_use]
    pub fn as_receipt_template(&self) -> ReceiptTemplate {
        ReceiptTemplate {
            header_keys: self.header_keys.clone(),
            footer_keys: self.footer_keys.clone(),
            ..ReceiptTemplate::default()
        }
    }
}

/// Why a written value is not a set of named templates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DocumentTemplateRefusal {
    /// Its shape is not a named template's: a field one does not have, a value of the wrong type, a
    /// token this release does not know, or an id named twice.
    #[error("it is not a list of named print templates")]
    NotATemplate,
    /// It is for a document kind this release cannot print a template on.
    #[error("it templates a document this release cannot print a template on")]
    KindNotTemplated,
    /// It breaks a limit: too many templates, keys or custom fields, or more than
    /// [`DOCUMENT_TEMPLATES_BYTES_MAX`] bytes.
    #[error("it is over the named print templates' limits")]
    OverLimit,
}

impl From<TemplateRefusal> for DocumentTemplateRefusal {
    fn from(refusal: TemplateRefusal) -> Self {
        match refusal {
            TemplateRefusal::NotATemplate => Self::NotATemplate,
            TemplateRefusal::OverLimit => Self::OverLimit,
        }
    }
}

/// The fields a named template carries beside its keys.
const OWN_FIELDS: &[&str] = &["template_id", "document_kind"];

/// The receipt template's fields a named template carries: those a kitchen ticket offers.
const KEY_FIELDS: &[&str] = &["header_keys", "footer_keys"];

/// Checks a written `receipt.document_templates` value and returns it read.
///
/// A list of at most [`DOCUMENT_TEMPLATES_MAX`] templates, each with a distinct well-formed
/// `template_id`, a known document kind in [`TEMPLATED_KINDS`], and header and footer keys within a
/// receipt template's limits, and no other field.
///
/// # Errors
///
/// [`DocumentTemplateRefusal`] naming what is wrong.
pub fn check_document_templates(
    value: &serde_json::Value,
) -> Result<Vec<DocumentTemplate>, DocumentTemplateRefusal> {
    if serde_json::to_vec(value).map_or(usize::MAX, |bytes| bytes.len())
        > DOCUMENT_TEMPLATES_BYTES_MAX
    {
        return Err(DocumentTemplateRefusal::OverLimit);
    }
    let items = value
        .as_array()
        .ok_or(DocumentTemplateRefusal::NotATemplate)?;
    if items.len() > DOCUMENT_TEMPLATES_MAX {
        return Err(DocumentTemplateRefusal::OverLimit);
    }
    for item in items {
        let mut object = item
            .as_object()
            .ok_or(DocumentTemplateRefusal::NotATemplate)?
            .clone();
        if !object
            .keys()
            .all(|key| OWN_FIELDS.contains(&key.as_str()) || KEY_FIELDS.contains(&key.as_str()))
        {
            return Err(DocumentTemplateRefusal::NotATemplate);
        }
        object.retain(|key, _| !OWN_FIELDS.contains(&key.as_str()));
        check_template(&serde_json::Value::Object(object))?;
    }
    let templates: Vec<DocumentTemplate> =
        serde_json::from_value(value.clone()).map_err(|_| DocumentTemplateRefusal::NotATemplate)?;
    for (index, named) in templates.iter().enumerate() {
        let twice = templates
            .iter()
            .take(index)
            .any(|earlier| earlier.template_id == named.template_id);
        if twice || !is_template_id(&named.template_id) {
            return Err(DocumentTemplateRefusal::NotATemplate);
        }
        let kind = named
            .document_kind
            .require()
            .map_err(|_| DocumentTemplateRefusal::NotATemplate)?;
        if !TEMPLATED_KINDS.contains(&kind) {
            return Err(DocumentTemplateRefusal::KindNotTemplated);
        }
    }
    Ok(templates)
}

/// Whether `id` is 1 to [`TEMPLATE_ID_MAX`] lowercase ASCII letters, digits and underscores, as a
/// binding's id is.
#[must_use]
pub fn is_template_id(id: &str) -> bool {
    id.len() <= TEMPLATE_ID_MAX && is_binding_id(id)
}

#[cfg(test)]
mod tests;
