// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET /v1/docs`: the integrator's API reference as a page
//! ([ADR-0287](../../../docs/adr/0287-integrators-read-a-reference-page-and-their-keys-name-a-partner-limit-its-networks-and-rotate-with-an-overlap.md)
//! decision 1).
//!
//! The page is rendered on the server from the very document `/v1/openapi.json` serves
//! ([`crate::openapi::ApiDoc`]), so it cannot drift from the handlers any more than the JSON can
//! ([ADR-0177](../../../docs/adr/0177-openapi-is-the-route-map.md)). It carries no script and loads
//! nothing from another origin: one inline stylesheet, which the cloud's own
//! `Content-Security-Policy` already allows. It is public, like the JSON, and holds no tenant data.
//!
//! The words are English because the document it renders is: the operation and schema descriptions
//! come from the handlers' rustdoc. A partner who wants another tool reads `/v1/openapi.json`.

use std::fmt::Write as _;

use serde_json::Value;

/// The `/v1` reference page, rendered from the generated document.
pub(crate) async fn api_reference_page() -> axum::response::Html<String> {
    let document = serde_json::to_value(<crate::openapi::ApiDoc as utoipa::OpenApi>::openapi())
        .unwrap_or(Value::Null);
    axum::response::Html(render(&document))
}

/// The HTTP methods an operation may be declared under, in the order the page lists them.
const METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];

/// Renders an OpenAPI 3.1 document as one self-contained HTML page.
pub(crate) fn render(document: &Value) -> String {
    let info = &document["info"];
    let title = text(&info["title"]);
    let mut page = String::with_capacity(16 * 1024);
    page.push_str("<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">");
    page.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">");
    let _ = write!(page, "<title>{}</title>", escape(&title));
    page.push_str(STYLE);
    page.push_str("</head><body><main>");
    let _ = write!(
        page,
        "<h1>{}</h1><p class=\"version\">Version {}</p><p>{}</p>",
        escape(&title),
        escape(&text(&info["version"])),
        inline(&text(&info["description"])),
    );
    page.push_str(
        "<p>The same reference as data: <a href=\"/v1/openapi.json\"><code>/v1/openapi.json</code></a>.</p>",
    );
    page.push_str(AUTHENTICATION);
    render_operations(document, &mut page);
    render_schemas(document, &mut page);
    page.push_str(WEBHOOKS);
    page.push_str("</main></body></html>\n");
    page
}

/// One section per operation, in path order.
fn render_operations(document: &Value, page: &mut String) {
    page.push_str("<h2 id=\"operations\">Operations</h2>");
    let Some(paths) = document["paths"].as_object() else {
        return;
    };
    for (path, item) in paths {
        for method in METHODS {
            let operation = &item[method];
            if operation.is_object() {
                render_operation(path, method, operation, page);
            }
        }
    }
}

fn render_operation(path: &str, method: &str, operation: &Value, page: &mut String) {
    let anchor = text(&operation["operationId"]);
    let _ = write!(
        page,
        "<section class=\"operation\" id=\"{}\"><h3><span class=\"method\">{}</span> <code>{}</code></h3>",
        escape(&anchor),
        escape(&method.to_ascii_uppercase()),
        escape(path),
    );
    let summary = text(&operation["summary"]);
    if !summary.is_empty() {
        let _ = write!(page, "<p>{}</p>", inline(&summary));
    }
    let description = text(&operation["description"]);
    if !description.is_empty() {
        let _ = write!(page, "<p>{}</p>", inline(&description));
    }
    let scopes = scopes(operation);
    if scopes.is_empty() {
        page.push_str("<p class=\"auth\">No API key needed.</p>");
    } else {
        let names: Vec<String> = scopes
            .iter()
            .map(|scope| format!("<code>{}</code>", escape(scope)))
            .collect();
        let _ = write!(
            page,
            "<p class=\"auth\">Needs an API key with the scope {}.</p>",
            names.join(", ")
        );
    }
    render_parameters(&operation["parameters"], page);
    if let Some(content) = operation["requestBody"]["content"].as_object() {
        for (media, body) in content {
            let _ = write!(
                page,
                "<p><strong>Request body</strong> <code>{}</code>: {}</p>",
                escape(media),
                type_of(&body["schema"]),
            );
        }
    }
    if let Some(responses) = operation["responses"].as_object() {
        page.push_str(
            "<table><thead><tr><th>Status</th><th>Meaning</th><th>Body</th></tr></thead><tbody>",
        );
        for (status, response) in responses {
            let body = response["content"]
                .as_object()
                .and_then(|content| content.values().next())
                .map(|media| type_of(&media["schema"]))
                .unwrap_or_default();
            let _ = write!(
                page,
                "<tr><td><code>{}</code></td><td>{}</td><td>{}</td></tr>",
                escape(status),
                inline(&text(&response["description"])),
                body,
            );
        }
        page.push_str("</tbody></table>");
    }
    page.push_str("</section>");
}

fn render_parameters(parameters: &Value, page: &mut String) {
    let Some(parameters) = parameters.as_array().filter(|list| !list.is_empty()) else {
        return;
    };
    page.push_str("<table><thead><tr><th>Parameter</th><th>In</th><th>Type</th><th>Required</th><th>Description</th></tr></thead><tbody>");
    for parameter in parameters {
        let _ = write!(
            page,
            "<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape(&text(&parameter["name"])),
            escape(&text(&parameter["in"])),
            type_of(&parameter["schema"]),
            if parameter["required"].as_bool() == Some(true) {
                "yes"
            } else {
                "no"
            },
            inline(&text(&parameter["description"])),
        );
    }
    page.push_str("</tbody></table>");
}

/// One table per named schema, each property with its type and whether it is required.
fn render_schemas(document: &Value, page: &mut String) {
    let Some(schemas) = document["components"]["schemas"].as_object() else {
        return;
    };
    page.push_str("<h2 id=\"schemas\">Schemas</h2>");
    for (name, schema) in schemas {
        let _ = write!(
            page,
            "<section class=\"schema\" id=\"schema-{0}\"><h3><code>{0}</code></h3>",
            escape(name)
        );
        let description = text(&schema["description"]);
        if !description.is_empty() {
            let _ = write!(page, "<p>{}</p>", inline(&description));
        }
        let required: Vec<&str> = schema["required"]
            .as_array()
            .map(|list| list.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if let Some(properties) = schema["properties"].as_object() {
            page.push_str("<table><thead><tr><th>Field</th><th>Type</th><th>Required</th><th>Description</th></tr></thead><tbody>");
            for (field, property) in properties {
                let _ = write!(
                    page,
                    "<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    escape(field),
                    type_of(property),
                    if required.contains(&field.as_str()) {
                        "yes"
                    } else {
                        "no"
                    },
                    inline(&text(&property["description"])),
                );
            }
            page.push_str("</tbody></table>");
        }
        page.push_str("</section>");
    }
}

/// The scopes an operation's security requirement names, across all its alternatives.
fn scopes(operation: &Value) -> Vec<String> {
    let mut found = Vec::new();
    for requirement in operation["security"].as_array().into_iter().flatten() {
        for scopes in requirement
            .as_object()
            .into_iter()
            .flat_map(|map| map.values())
        {
            for scope in scopes.as_array().into_iter().flatten() {
                if let Some(scope) = scope.as_str() {
                    found.push(scope.to_owned());
                }
            }
        }
    }
    found
}

/// A schema's type as HTML: a link to a named schema, `array of …`, or the JSON type (with `null`
/// when the field may be absent).
fn type_of(schema: &Value) -> String {
    if let Some(reference) = schema["$ref"].as_str() {
        let name = reference.rsplit('/').next().unwrap_or(reference);
        return format!("<a href=\"#schema-{0}\"><code>{0}</code></a>", escape(name));
    }
    if let Some(alternatives) = schema["oneOf"]
        .as_array()
        .or_else(|| schema["anyOf"].as_array())
    {
        let names: Vec<String> = alternatives.iter().map(type_of).collect();
        return names.join(" or ");
    }
    let base = match &schema["type"] {
        Value::String(name) => name.clone(),
        Value::Array(names) => names
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" or "),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Object(_) => String::new(),
    };
    if base == "array" {
        return format!("array of {}", type_of(&schema["items"]));
    }
    let format = text(&schema["format"]);
    if format.is_empty() {
        escape(&base)
    } else {
        format!("{} ({})", escape(&base), escape(&format))
    }
}

/// A JSON string's value, or empty for anything else.
fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// Escapes text for HTML element content and quoted attribute values.
fn escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for character in raw.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// Escapes rustdoc prose and turns its `` `code` `` spans into `<code>`; everything else stays text.
fn inline(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for (index, part) in escape(raw).split('`').enumerate() {
        if index % 2 == 1 {
            out.push_str("<code>");
            out.push_str(part);
            out.push_str("</code>");
        } else {
            out.push_str(part);
        }
    }
    out
}

const STYLE: &str = "<style>\
body{margin:0;background:#fff;color:#1a1a1a;font:16px/1.5 system-ui,sans-serif}\
main{max-width:960px;margin:0 auto;padding:16px}\
h1{margin-bottom:0}.version{color:#555;margin-top:4px}\
h2{border-bottom:1px solid #ddd;padding-bottom:4px;margin-top:40px}\
section{margin:24px 0}\
code{font:14px ui-monospace,monospace;background:#f3f3f3;padding:1px 4px;border-radius:3px}\
pre{background:#f3f3f3;padding:12px;overflow-x:auto}pre code{padding:0}\
.method{display:inline-block;min-width:56px;font:600 14px ui-monospace,monospace;color:#0b5394}\
.auth{color:#444}\
table{border-collapse:collapse;width:100%;margin:8px 0;display:block;overflow-x:auto}\
th,td{border:1px solid #ddd;padding:4px 8px;text-align:left;vertical-align:top}\
th{background:#f7f7f7}\
@media (prefers-color-scheme:dark){body{background:#121212;color:#e6e6e6}\
code,pre{background:#262626}th{background:#1e1e1e}th,td{border-color:#333}\
.version,.auth{color:#aaa}.method{color:#8ab4f8}a{color:#8ab4f8}}\
</style>";

const AUTHENTICATION: &str = "<h2 id=\"authentication\">Authentication</h2>\
<p>Every operation below needs an API key, sent as <code>Authorization: Bearer pos_&lt;id&gt;_&lt;secret&gt;</code>. \
The deployment's Owner or Admin issues it in POS Console → API keys and sees the token once; the cloud keeps only its hash. \
A key acts for one tenant, may be bound to one store, holds only the scopes it was given, and may expire.</p>\
<ul><li><code>401</code>: the key is missing, malformed, unknown, revoked or expired. The answer does not say which.</li>\
<li><code>403</code>: the key is valid but lacks the scope, or is bound to another store.</li>\
<li><code>429</code>: the tenant's rate limit is spent; wait and retry.</li></ul>";

const WEBHOOKS: &str = "<h2 id=\"webhooks\">Webhooks</h2>\
<p>A webhook endpoint registered in POS Console receives each new page of a store's events as an HTTPS <code>POST</code>. \
The signing secret is shown once when the endpoint is registered. Each delivery carries three headers:</p>\
<ul><li><code>pos-signature-time</code>: Unix seconds when the delivery was signed.</li>\
<li><code>pos-signature</code>: <code>v1=</code> followed by the lower-case hex of <code>HMAC-SHA256(secret, \"{pos-signature-time}.{body}\")</code>.</li>\
<li><code>pos-delivery-id</code>: the page's idempotency key. A retry of the same page carries the same value; process it once.</li></ul>\
<p>To accept a delivery: recompute the signature over the raw body, compare it in constant time, \
and refuse a timestamp more than 300 seconds from your clock. Answer <code>2xx</code> only after you have stored the page; \
anything else is retried, and an endpoint that fails for 24 hours is disabled until it is re-enabled in POS Console.</p>\
<pre><code>expected = \"v1=\" + hex(hmac_sha256(secret, timestamp + \".\" + raw_body))\n\
valid    = constant_time_equal(expected, header[\"pos-signature\"])\n\
           and abs(now() - int(timestamp)) &lt;= 300</code></pre>";

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{escape, inline, render};

    #[test]
    fn the_page_lists_every_public_operation_with_its_scope() {
        let document = serde_json::to_value(<crate::openapi::ApiDoc as utoipa::OpenApi>::openapi())
            .unwrap_or_default();
        let page = render(&document);
        assert!(page.starts_with("<!doctype html>"));
        for path in ["/v1/orders", "/v1/stores/{store_id}/rollups/daily"] {
            assert!(
                page.contains(&format!("<code>{path}</code>")),
                "{path} is missing"
            );
        }
        assert!(page.contains("<code>place_orders</code>"));
        assert!(page.contains("<code>read_rollups</code>"));
        assert!(page.contains("id=\"schema-OrderRequest\""));
        assert!(page.contains("pos-signature-time"));
    }

    #[test]
    fn the_page_runs_no_script_and_loads_nothing_from_elsewhere() {
        let document = serde_json::to_value(<crate::openapi::ApiDoc as utoipa::OpenApi>::openapi())
            .unwrap_or_default();
        let page = render(&document).to_ascii_lowercase();
        assert!(!page.contains("<script"));
        assert!(!page.contains("http://"));
        assert!(!page.contains("https://"));
        for handler in ["onload=", "onclick=", "onerror=", "javascript:"] {
            assert!(!page.contains(handler), "{handler}");
        }
    }

    #[test]
    fn text_from_the_document_is_escaped() {
        let document = json!({
            "info": {"title": "<b>x</b>", "version": "1", "description": "`<i>`"},
            "paths": {"/v1/a": {"get": {
                "operationId": "a\"b",
                "summary": "<script>alert(1)</script>",
                "responses": {"200": {"description": "ok & fine"}}
            }}}
        });
        let page = render(&document);
        assert!(!page.contains("<script>"));
        assert!(page.contains("&lt;script&gt;"));
        assert!(page.contains("<code>&lt;i&gt;</code>"));
        assert!(page.contains("id=\"a&quot;b\""));
        assert!(page.contains("ok &amp; fine"));
    }

    #[test]
    fn backticks_become_code_and_nothing_else_does() {
        assert_eq!(inline("a `b` c"), "a <code>b</code> c");
        assert_eq!(escape("'"), "&#39;");
    }
}
