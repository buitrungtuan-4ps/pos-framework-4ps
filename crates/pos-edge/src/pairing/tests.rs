// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

use super::{
    CODE_TTL, Code, DeviceToken, MAX_FAILED_REDEMPTIONS, Minter, PairError, Pairing,
    REDEEM_LOCKOUT, Redeemed, fs, hosted_pairing_url, pairing_url,
};
use pos_proto::time::Timestamp;

fn at(ms: i64) -> Timestamp {
    Timestamp::from_milliseconds_since_epoch(ms).expect("valid instant")
}

/// Redeems and reduces the outcome to the token, the shape the tests below were written against
/// before the attempt budget gave "not now" an answer of its own. The budget itself is asserted
/// on the full [`Redeemed`] in its own tests.
async fn redeem(
    pairing: &Pairing,
    code: &Code,
    now: Timestamp,
) -> Result<Option<DeviceToken>, PairError> {
    pairing.redeem(code, now).await.map(Redeemed::token)
}

#[test]
fn a_code_is_always_six_digits() {
    assert_eq!(Code::from_entropy([0, 0, 0]).as_str(), "000000");
    assert_eq!(Code::from_entropy([0, 0, 1]).as_str(), "000001");
    let code = Code::from_entropy([0xFF, 0xFF, 0xFF]);
    assert_eq!(code.as_str().len(), 6);
    assert!(code.as_str().chars().all(|c| c.is_ascii_digit()));
}

#[test]
fn a_device_token_is_thirty_two_hex_characters() {
    let token = DeviceToken::from_entropy([0xAB; 16]);
    assert_eq!(token.as_str(), "abababababababababababababababab");
}

#[test]
fn a_hosted_store_pairs_over_its_public_origin() {
    // The second form (ADR-0111): a device that is not on the edge's LAN cannot reach a raw IP,
    // so the URL names the origin the box was given instead. The code still rides in the query,
    // so a scan still pairs in one step.
    let code = Code::from_entropy([1, 2, 3]);
    let origin = url::Url::parse("https://till.example").expect("an absolute origin");
    let url = hosted_pairing_url(&origin, &code).expect("an origin joins with a path");
    assert_eq!(
        url,
        format!("https://till.example/pair?code={}", code.as_str())
    );
}

#[test]
fn a_hosted_origin_keeps_the_port_its_operator_gave_it() {
    // A hosted edge behind a non-default port is an ordinary deployment, and dropping the port
    // would hand the operator a URL that resolves to something else entirely.
    let code = Code::from_entropy([9, 9, 9]);
    let origin = url::Url::parse("https://till.example:8443").expect("an absolute origin");
    let url = hosted_pairing_url(&origin, &code).expect("an origin joins with a path");
    assert!(
        url.starts_with("https://till.example:8443/pair?code="),
        "the port must survive; got {url}",
    );
}

#[test]
fn a_hosted_origin_with_a_path_still_pairs_at_the_root() {
    // `/pair` is an absolute path, so it replaces any path the operator's origin carried rather
    // than nesting under it. The edge serves the pairing screen at the root and nowhere else.
    let code = Code::from_entropy([4, 5, 6]);
    let origin = url::Url::parse("https://till.example/store/one").expect("an absolute origin");
    let url = hosted_pairing_url(&origin, &code).expect("an origin joins with a path");
    assert!(
        url.starts_with("https://till.example/pair?code="),
        "the path must be the edge's own; got {url}",
    );
}

#[test]
fn the_pairing_url_carries_the_code_over_raw_ip() {
    let code = Code::from_entropy([0, 0, 42]);
    let url = pairing_url("192.168.1.42".parse().expect("ip"), 8787, &code);
    assert_eq!(url, "http://192.168.1.42:8787/pair?code=000042");
}

/// Drives a future on a current-thread runtime. `redeem` is async because it may write to a
/// registry; with none composed it never actually suspends.
fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("build a current-thread runtime")
        .block_on(future)
}

#[test]
fn a_walk_of_the_code_space_shuts_the_endpoint() {
    // S4: six digits is a million values and nothing counted a wrong one, so anything that could
    // reach the box's HTTP port could walk the space at request speed.
    let pairing = Pairing::new();
    let wrong = Code::parse("000001").expect("six digits");

    for attempt in 1..MAX_FAILED_REDEMPTIONS {
        assert_eq!(
            block_on(pairing.redeem(&wrong, at(0))).expect("redeem"),
            Redeemed::Rejected,
            "attempt {attempt} is an ordinary refusal"
        );
    }

    let shut = block_on(pairing.redeem(&wrong, at(0))).expect("redeem");
    let lockout_ms = i64::try_from(REDEEM_LOCKOUT.as_millis()).expect("fits");
    assert_eq!(
        shut,
        Redeemed::TooManyAttempts {
            until_ms: lockout_ms
        }
    );
}

#[test]
fn a_shut_endpoint_does_not_burn_the_live_code_an_operator_is_about_to_use() {
    // The budget is checked before the code table is touched. Otherwise a script's last guess
    // would consume the single-use code the operator standing at the box is reading off it.
    let pairing = Pairing::new();
    let (code, _) = pairing.mint(at(0), Minter::Boot).expect("mint");
    let wrong = Code::parse("000001").expect("six digits");
    for _ in 0..MAX_FAILED_REDEMPTIONS {
        let _ = block_on(pairing.redeem(&wrong, at(0)));
    }

    // The real code, presented while shut: refused, and still live afterwards.
    assert!(matches!(
        block_on(pairing.redeem(&code, at(0))).expect("redeem"),
        Redeemed::TooManyAttempts { .. }
    ));
    let lockout_ms = i64::try_from(REDEEM_LOCKOUT.as_millis()).expect("fits");
    assert!(
        block_on(redeem(&pairing, &code, at(lockout_ms)))
            .expect("redeem")
            .is_some(),
        "once the lockout elapses the operator's code still pairs"
    );
}

#[test]
fn pairing_a_device_clears_the_failures_before_it() {
    // The next device an operator pairs must not inherit a stranger's guesses.
    let pairing = Pairing::new();
    let wrong = Code::parse("000001").expect("six digits");
    for _ in 1..MAX_FAILED_REDEMPTIONS {
        let _ = block_on(pairing.redeem(&wrong, at(0)));
    }

    let (code, _) = pairing.mint(at(0), Minter::Boot).expect("mint");
    assert!(
        block_on(redeem(&pairing, &code, at(0)))
            .expect("redeem")
            .is_some(),
        "the budget is not yet spent, so a good code still pairs"
    );

    // One more wrong code would have been the tenth and shut the box; it is now the first.
    assert_eq!(
        block_on(pairing.redeem(&wrong, at(0))).expect("redeem"),
        Redeemed::Rejected
    );
}

#[test]
fn a_minted_code_redeems_once() {
    let pairing = Pairing::new();
    let (code, _) = pairing.mint(at(0), Minter::Boot).expect("mint");

    let token = block_on(redeem(&pairing, &code, at(1_000))).expect("redeem");
    assert!(token.is_some(), "a fresh code pairs a device");
    assert_eq!(pairing.issued_count(), 1);

    // Single use: the same code cannot pair a second device.
    assert!(
        block_on(redeem(&pairing, &code, at(2_000)))
            .expect("redeem again")
            .is_none(),
        "a redeemed code is spent"
    );
    assert_eq!(pairing.issued_count(), 1);
}

#[test]
fn the_pairing_file_holds_the_url_owner_only_and_nothing_else() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let path = directory.path().join("state").join("pairing-url.txt");
    let pairing = Pairing::new().with_pairing_file(Some(path.clone()));

    pairing.publish_pairing_url("http://10.0.0.4:8080/pair?code=428913");

    assert_eq!(
        fs::read_to_string(&path).expect("the parents were created and the file written"),
        "http://10.0.0.4:8080/pair?code=428913\n"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&path)
            .expect("the file exists")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "mode was {:o}", mode & 0o777);
    }
}

#[test]
fn a_second_boot_truncates_rather_than_leaving_a_stale_tail() {
    // The failure a plain append would produce: a shorter URL over a longer one leaves the tail
    // of a *previous* boot's code behind, and an operator pastes a code that cannot redeem.
    let directory = tempfile::tempdir().expect("a temporary directory");
    let path = directory.path().join("pairing-url.txt");
    let pairing = Pairing::new().with_pairing_file(Some(path.clone()));

    pairing.publish_pairing_url("https://a-store.example.com/pair?code=111111");
    pairing.publish_pairing_url("/pair?code=222222");

    let held = fs::read_to_string(&path).expect("the file");
    assert_eq!(held, "/pair?code=222222\n");
    assert!(
        !held.contains("111111"),
        "the previous boot's code survived"
    );
}

#[test]
fn pairing_a_device_deletes_the_file_the_operator_read_the_code_out_of() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let path = directory.path().join("pairing-url.txt");
    let pairing = Pairing::new().with_pairing_file(Some(path.clone()));
    let (code, _) = pairing.mint(at(0), Minter::Boot).expect("mint");
    pairing.publish_pairing_url(&pairing_url(
        "10.0.0.4".parse().expect("an address"),
        8080,
        &code,
    ));
    assert!(path.exists(), "the file was not written in the first place");

    let token = block_on(redeem(&pairing, &code, at(1_000))).expect("redeem");

    assert!(token.is_some(), "the code did not redeem");
    assert!(
        !path.exists(),
        "the pairing file outlived the code it carried"
    );
}

#[test]
fn a_refused_redemption_leaves_the_file_alone_so_a_typo_is_not_fatal() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let path = directory.path().join("pairing-url.txt");
    let pairing = Pairing::new().with_pairing_file(Some(path.clone()));
    let (live, _) = pairing.mint(at(0), Minter::Boot).expect("mint");
    pairing.publish_pairing_url(&pairing_url(
        "10.0.0.4".parse().expect("an address"),
        8080,
        &live,
    ));

    let wrong = Code::parse("000000").expect("a well-formed code");
    assert!(
        block_on(redeem(&pairing, &wrong, at(1_000)))
            .expect("redeem")
            .is_none(),
        "an unknown code paired a device"
    );

    assert!(
        path.exists(),
        "one mistyped digit destroyed the only copy of the live code"
    );
    assert!(
        block_on(redeem(&pairing, &live, at(2_000)))
            .expect("redeem")
            .is_some(),
        "the live code no longer redeems"
    );
    assert!(!path.exists(), "and then it was not cleaned up");
}

#[test]
fn a_pairing_with_no_file_touches_the_filesystem_at_all() {
    // Every test above this line, every example, and every Linux unit take this path.
    let pairing = Pairing::new();
    pairing.publish_pairing_url("http://10.0.0.4:8080/pair?code=428913");
    let (code, _) = pairing.mint(at(0), Minter::Boot).expect("mint");
    assert!(
        block_on(redeem(&pairing, &code, at(1_000)))
            .expect("redeem")
            .is_some()
    );
}

#[test]
fn a_digest_is_stable_per_token_and_differs_between_tokens() {
    // The property the digest-keyed map rests on: resolving is `device_for` hashing what the
    // client sent, so the same token must always hash the same way and two tokens must not
    // collide. (That the *resolution* works is the test below; this is about the key.)
    let token = DeviceToken::from_entropy([0xAB; 16]);
    let other = DeviceToken::from_entropy([0x11; 16]);
    assert_eq!(token.digest(), token.digest(), "stable");
    assert_ne!(token.digest(), other.digest(), "no collision");
    assert_eq!(token.digest().to_hex().len(), 64);
    assert!(
        !token.digest().to_hex().contains(token.as_str()),
        "the digest does not contain the token it came from"
    );
}

#[test]
fn revoking_stops_a_token_resolving() {
    // With no registry composed this exercises the in-memory half only; the durable half is
    // proven by the DeviceRegistry contract suite, which both implementations pass.
    let pairing = Pairing::new();
    let (code, _) = pairing.mint(at(0), Minter::Boot).expect("mint");
    let token = block_on(redeem(&pairing, &code, at(1_000)))
        .expect("redeem")
        .expect("a fresh code pairs a device");
    let device = pairing.device_for(&token).expect("resolves");

    block_on(pairing.revoke(device)).expect("no registry, so no failure");
    assert!(
        pairing.device_for(&token).is_none(),
        "a revoked device's token authenticates nothing"
    );
    assert_eq!(pairing.issued_count(), 0);
    // Idempotent: an operator unsure it worked runs it again.
    block_on(pairing.revoke(device)).expect("revoking twice is a no-op");
}

#[test]
fn revoke_all_is_the_break_glass() {
    let pairing = Pairing::new();
    // Mint, redeem, mint, redeem — the real shape of commissioning two tills, now that a mint
    // replaces the live code rather than adding beside it (ADR-0118).
    let (first, _) = pairing.mint(at(0), Minter::Boot).expect("mint");
    let one = block_on(redeem(&pairing, &first, at(1_000)))
        .expect("redeem")
        .expect("token");
    let (second, _) = pairing.mint(at(1_000), Minter::Boot).expect("mint");
    let two = block_on(redeem(&pairing, &second, at(1_000)))
        .expect("redeem")
        .expect("token");
    assert_eq!(pairing.issued_count(), 2);

    block_on(pairing.revoke_all()).expect("no registry, so no failure");
    assert!(pairing.device_for(&one).is_none());
    assert!(pairing.device_for(&two).is_none());
    assert_eq!(pairing.issued_count(), 0);
}

#[test]
fn paired_devices_lists_every_device_newest_first() {
    // Production-readiness O1: `revoke` takes a device id and, until this, no surface handed one
    // out — so an operator with a lost till had nothing to act on but the break-glass.
    let pairing = Pairing::new();
    let (first, _) = pairing.mint(at(0), Minter::Boot).expect("mint");
    block_on(redeem(&pairing, &first, at(1_000)))
        .expect("redeem")
        .expect("token");
    let (second, _) = pairing.mint(at(2_000), Minter::Boot).expect("mint");
    block_on(redeem(&pairing, &second, at(9_000)))
        .expect("redeem")
        .expect("token");

    let listed = pairing.paired_devices();
    assert_eq!(listed.len(), 2, "both paired devices are listed");
    assert_eq!(
        listed[0].1.as_milliseconds_since_epoch(),
        9_000,
        "newest first — the tablet paired most recently is the one an operator just set up"
    );
    assert_eq!(listed[1].1.as_milliseconds_since_epoch(), 1_000);

    // Retiring one leaves the other listed and usable, which is the whole point of naming a
    // device rather than reaching for the break-glass.
    block_on(pairing.revoke(listed[0].0)).expect("no registry, so no failure");
    let listed = pairing.paired_devices();
    assert_eq!(listed.len(), 1, "only the retired device left the list");
    assert_eq!(listed[0].1.as_milliseconds_since_epoch(), 1_000);
}

#[test]
fn paired_at_names_one_device_and_nothing_once_it_is_retired() {
    let pairing = Pairing::new();
    let (first, _) = pairing.mint(at(0), Minter::Boot).expect("mint");
    let first = block_on(redeem(&pairing, &first, at(1_000)))
        .expect("redeem")
        .expect("token");
    let (second, _) = pairing.mint(at(2_000), Minter::Boot).expect("mint");
    let second = block_on(redeem(&pairing, &second, at(9_000)))
        .expect("redeem")
        .expect("token");
    let first = pairing
        .device_for(&first)
        .expect("the first device is paired");
    let second = pairing
        .device_for(&second)
        .expect("the second device is paired");
    let paired_ms = |device_id| {
        pairing
            .paired_at(device_id)
            .map(Timestamp::as_milliseconds_since_epoch)
    };

    assert_eq!(paired_ms(first), Some(1_000), "each device's own instant");
    assert_eq!(paired_ms(second), Some(9_000));

    block_on(pairing.revoke(second)).expect("no registry, so no failure");
    assert_eq!(
        paired_ms(second),
        None,
        "a retired device has no pairing to report"
    );
    assert_eq!(
        paired_ms(first),
        Some(1_000),
        "and its neighbour keeps its own"
    );
}

#[test]
fn debug_reports_counts_and_never_a_digest() {
    let pairing = Pairing::new();
    let (code, _) = pairing.mint(at(0), Minter::Boot).expect("mint");
    let token = block_on(redeem(&pairing, &code, at(1_000)))
        .expect("redeem")
        .expect("token");
    let shown = format!("{pairing:?}");
    assert!(shown.contains("issued: 1"), "got {shown}");
    assert!(shown.contains("durable: false"), "got {shown}");
    assert!(
        !shown.contains(token.as_str()),
        "a token must not reach a log through Debug"
    );
    assert!(
        !shown.contains(&token.digest().to_hex()),
        "nor a digest, which correlates a device across restarts"
    );
}

#[test]
fn an_expired_code_does_not_redeem() {
    let pairing = Pairing::new();
    let (code, _) = pairing.mint(at(0), Minter::Boot).expect("mint");
    let past_ttl = i64::try_from(CODE_TTL.as_millis()).expect("fits") + 1;
    assert!(
        block_on(redeem(&pairing, &code, at(past_ttl)))
            .expect("redeem")
            .is_none(),
        "a code past its TTL is dead"
    );
}

#[test]
fn an_unknown_code_does_not_redeem() {
    let pairing = Pairing::new();
    let stranger = Code::from_entropy([1, 2, 3]);
    assert!(
        block_on(redeem(&pairing, &stranger, at(0)))
            .expect("redeem")
            .is_none()
    );
}

#[test]
fn parse_accepts_the_shape_from_entropy_produces_and_rejects_others() {
    let issued = DeviceToken::from_entropy([0xAB; 16]);
    assert_eq!(DeviceToken::parse(issued.as_str()), Some(issued));
    assert!(DeviceToken::parse("").is_none());
    assert!(DeviceToken::parse("tooshort").is_none());
    assert!(
        DeviceToken::parse("ABABABABABABABABABABABABABABABAB").is_none(),
        "uppercase is not the lowercase hex from_entropy emits"
    );
    assert!(
        DeviceToken::parse("zbababababababababababababababab").is_none(),
        "a non-hex character is rejected"
    );
}

#[test]
fn a_redeemed_token_resolves_to_its_device_and_a_stranger_does_not() {
    let pairing = Pairing::new();
    let (code, _) = pairing.mint(at(0), Minter::Boot).expect("mint");
    let token = block_on(redeem(&pairing, &code, at(1_000)))
        .expect("redeem")
        .expect("a fresh code pairs");

    let device = pairing.device_for(&token);
    assert!(device.is_some(), "the issued token authenticates a device");

    // A well-formed but never-issued token authenticates nothing.
    let stranger = DeviceToken::from_entropy([0x11; 16]);
    assert_eq!(pairing.device_for(&stranger), None);
}
