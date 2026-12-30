// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The trusted-hop rule behind [`client_ip`]. Worth pinning directly because the value feeds the
//! `/admin/login` sliding-window rate limit, and the first version of this function read the
//! *leftmost* `X-Forwarded-For` hop — a value the client writes — so a guesser could mint a fresh
//! bucket per attempt and never meet the throttle. These are the tests that would have caught it.
//!
//! The hop count is now configuration ([ADR-0090](../../../../docs/adr/0090-tls-postures.md)), so
//! both postures are covered: `ONE_PROXY` is the bundled Caddy alone, `TWO_PROXIES` is
//! `TLS_MODE=external`, where a load balancer terminates TLS in front of it.
use super::{DEFAULT_TRUSTED_PROXY_HOPS, client_ip};
use axum::http::{HeaderMap, HeaderName};

/// The bundled Caddy alone — every posture but `external`.
const ONE_PROXY: usize = 1;
/// An upstream terminator in front of Caddy: `TLS_MODE=external`.
const TWO_PROXIES: usize = 2;

fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        map.insert(
            name.parse::<HeaderName>()
                .expect("a valid test header name"),
            value.parse().expect("a valid test header value"),
        );
    }
    map
}

#[test]
fn one_proxy_hop_is_the_address_the_proxy_saw() {
    let map = headers(&[("x-forwarded-for", "203.0.113.9")]);
    assert_eq!(client_ip(&map, ONE_PROXY), Some("203.0.113.9"));
}

#[test]
fn a_client_supplied_leading_hop_is_ignored() {
    // The attack the old behaviour allowed: Caddy appends rather than replaces, so anything the
    // client puts in the header arrives to the LEFT of the address Caddy actually observed.
    // Trusting the left end let a password guesser rotate buckets at will.
    let map = headers(&[("x-forwarded-for", "1.1.1.1, 203.0.113.9")]);
    assert_eq!(
        client_ip(&map, ONE_PROXY),
        Some("203.0.113.9"),
        "the trusted hop is the one this deployment appended, not the one the caller claimed"
    );
}

#[test]
fn a_long_forged_chain_still_resolves_to_the_real_peer() {
    let map = headers(&[("x-forwarded-for", "9.9.9.9, 8.8.8.8, 7.7.7.7, 203.0.113.9")]);
    assert_eq!(client_ip(&map, ONE_PROXY), Some("203.0.113.9"));
}

#[test]
fn surrounding_whitespace_does_not_change_the_hop() {
    let map = headers(&[("x-forwarded-for", "1.1.1.1 ,  203.0.113.9  ")]);
    assert_eq!(client_ip(&map, ONE_PROXY), Some("203.0.113.9"));
}

#[test]
fn no_forwarding_header_is_none_rather_than_a_guess() {
    // A request that did not come through the proxy. Callers key this as one shared bucket, which
    // over-throttles a direct caller instead of exempting it — an absent header must not be a way
    // through either.
    assert_eq!(client_ip(&headers(&[]), ONE_PROXY), None);
}

#[test]
fn x_real_ip_is_deliberately_not_a_fallback() {
    // Single-valued and client-settable, with no chain to count back along: honouring it would
    // reopen the hole this function closes.
    let map = headers(&[("x-real-ip", "1.1.1.1")]);
    assert_eq!(client_ip(&map, ONE_PROXY), None);
}

#[test]
fn an_empty_header_is_none() {
    let map = headers(&[("x-forwarded-for", "")]);
    assert_eq!(client_ip(&map, ONE_PROXY), None);
}

#[test]
fn the_default_hop_count_is_one_trusted_proxy() {
    // The default has to match the deployment the repository ships (ADR-0044): one Caddy.
    let map = headers(&[("x-forwarded-for", "1.1.1.1, 203.0.113.9")]);
    assert_eq!(DEFAULT_TRUSTED_PROXY_HOPS, ONE_PROXY);
    assert_eq!(
        client_ip(&map, DEFAULT_TRUSTED_PROXY_HOPS),
        Some("203.0.113.9")
    );
}

#[test]
fn two_trusted_proxies_reach_past_the_upstream_terminator() {
    // TLS_MODE=external: the terminator appends the client, then Caddy appends the terminator.
    // The real client is two entries back, and this is the case that made the count
    // configuration — at one hop this would key every request on the terminator's address.
    let map = headers(&[("x-forwarded-for", "203.0.113.9, 10.0.0.7")]);
    assert_eq!(
        client_ip(&map, TWO_PROXIES),
        Some("203.0.113.9"),
        "with two trusted hops the client is the entry before the two we appended"
    );
    assert_eq!(
        client_ip(&map, ONE_PROXY),
        Some("10.0.0.7"),
        "and at one hop it would be the terminator — the misconfiguration this pins"
    );
}

#[test]
fn two_trusted_proxies_still_ignore_a_forged_prefix() {
    let map = headers(&[("x-forwarded-for", "1.1.1.1, 2.2.2.2, 203.0.113.9, 10.0.0.7")]);
    assert_eq!(client_ip(&map, TWO_PROXIES), Some("203.0.113.9"));
}

#[test]
fn a_chain_shorter_than_the_hop_count_falls_back_to_its_first_entry() {
    // A misconfigured deployment, or an upstream that sent no chain of its own. Saturating at the
    // first entry is the conservative answer: it is the only address present, and it is one this
    // deployment or its trusted proxy wrote — never a value further left that a client chose.
    let map = headers(&[("x-forwarded-for", "10.0.0.7")]);
    assert_eq!(client_ip(&map, TWO_PROXIES), Some("10.0.0.7"));
}
