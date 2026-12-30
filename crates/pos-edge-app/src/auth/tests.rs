// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

/// A fixed 16-byte salt, so a hashed fixture is deterministic. Tests only.
const SALT: &[u8] = b"a-fixed-test-slt";

use super::{Lockout, LockoutPolicy, SignIn, verify_pin};
use argon2::Argon2;
use argon2::password_hash::PasswordHasher as _;
use pos_proto::ids::EmployeeId;
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;

fn at(ms: i64) -> Timestamp {
    Timestamp::from_milliseconds_since_epoch(ms).expect("valid instant")
}

fn employee() -> EmployeeId {
    EmployeeId::new(Ulid::from_u128(7))
}

/// The numbers every store ran before the `session` node: five wrong PINs, five minutes.
fn usual() -> LockoutPolicy {
    LockoutPolicy::default()
}

const MAX_FAILURES: u32 = 5;

/// A real Argon2id PHC hash of `pin`, computed with a fixed salt so the test needs no RNG.
fn hash_of(pin: &str) -> String {
    Argon2::default()
        .hash_password_with_salt(pin.as_bytes(), SALT)
        .expect("hash")
        .to_string()
}

#[test]
fn a_correct_pin_verifies_and_a_wrong_one_does_not() {
    let hash = hash_of("2468");
    assert!(verify_pin(&hash, "2468"));
    assert!(!verify_pin(&hash, "1357"));
}

#[test]
fn a_malformed_stored_hash_is_never_a_way_in() {
    assert!(!verify_pin("not-a-phc-string", "2468"));
    assert!(!verify_pin("", ""));
}

#[test]
fn five_failures_lock_the_employee_out_for_five_minutes() {
    let lockout = Lockout::new();
    let who = employee();

    // Four wrong attempts count down without locking.
    for expected_remaining in (1..MAX_FAILURES).rev() {
        match lockout.record(who, false, at(0), usual()) {
            SignIn::Wrong { remaining } => assert_eq!(remaining, expected_remaining),
            other => panic!("expected Wrong, got {other:?}"),
        }
    }
    // The fifth locks out, five minutes from now.
    match lockout.record(who, false, at(1_000), usual()) {
        SignIn::LockedOut { until_ms } => assert_eq!(until_ms, 1_000 + 5 * 60 * 1_000),
        other => panic!("expected LockedOut, got {other:?}"),
    }
}

#[test]
fn a_correct_pin_while_locked_out_is_still_refused() {
    let lockout = Lockout::new();
    let who = employee();
    for _ in 0..MAX_FAILURES {
        let _ = lockout.record(who, false, at(0), usual());
    }
    // Even a correct PIN one second later is refused: the lockout must be served.
    assert!(matches!(
        lockout.record(who, true, at(1_000), usual()),
        SignIn::LockedOut { .. }
    ));
}

#[test]
fn the_lockout_lifts_after_the_window_and_the_count_resets() {
    let lockout = Lockout::new();
    let who = employee();
    for _ in 0..MAX_FAILURES {
        let _ = lockout.record(who, false, at(0), usual());
    }
    // Just past five minutes, a correct PIN is accepted again.
    let after = 5 * 60 * 1_000 + 1;
    assert_eq!(lockout.record(who, true, at(after), usual()), SignIn::Ok);
    // And the counter reset: one failure now reports four remaining, not zero.
    assert_eq!(
        lockout.record(who, false, at(after + 1), usual()),
        SignIn::Wrong {
            remaining: MAX_FAILURES - 1
        }
    );
}

#[test]
fn a_success_resets_the_failure_count() {
    let lockout = Lockout::new();
    let who = employee();
    let _ = lockout.record(who, false, at(0), usual());
    let _ = lockout.record(who, false, at(0), usual());
    assert_eq!(lockout.record(who, true, at(0), usual()), SignIn::Ok);
    // Back to a full allowance.
    assert_eq!(
        lockout.record(who, false, at(0), usual()),
        SignIn::Wrong {
            remaining: MAX_FAILURES - 1
        }
    );
}

#[test]
fn authenticate_combines_verification_and_lockout() {
    let lockout = Lockout::new();
    let who = employee();
    let hash = hash_of("2468");

    assert_eq!(
        lockout.authenticate(who, &hash, "2468", at(0), usual()),
        SignIn::Ok
    );
    assert_eq!(
        lockout.authenticate(who, &hash, "0000", at(0), usual()),
        SignIn::Wrong {
            remaining: MAX_FAILURES - 1
        }
    );
}

/// A `session` node carrying `fields`, as a store publishes it (ADR-0160).
fn published(fields: serde_json::Value) -> pos_proto::session::PublishedSession {
    serde_json::from_value(fields).expect("the node parses")
}

#[test]
fn a_store_locks_out_after_its_own_number_of_attempts_for_its_own_minutes() {
    let lockout = Lockout::new();
    let who = employee();
    let strict = LockoutPolicy::of(&published(
        serde_json::json!({ "lockout_attempts": 3, "lockout_minutes": 1 }),
    ));

    assert_eq!(
        lockout.record(who, false, at(0), strict),
        SignIn::Wrong { remaining: 2 }
    );
    assert_eq!(
        lockout.record(who, false, at(0), strict),
        SignIn::Wrong { remaining: 1 }
    );
    assert_eq!(
        lockout.record(who, false, at(1_000), strict),
        SignIn::LockedOut {
            until_ms: 1_000 + 60 * 1_000
        },
        "the third wrong PIN locks out, for one minute"
    );
    assert_eq!(
        lockout.record(who, true, at(1_000 + 60 * 1_000), strict),
        SignIn::Ok,
        "and a minute later the right PIN is let in"
    );
}

#[test]
fn a_number_published_mid_count_applies_from_the_next_attempt() {
    let lockout = Lockout::new();
    let who = employee();
    for _ in 0..3 {
        let _ = lockout.record(who, false, at(0), usual());
    }
    // Three failures counted against five; the store now allows three, so the next failure is
    // past the number and locks.
    let strict = LockoutPolicy::of(&published(serde_json::json!({ "lockout_attempts": 3 })));
    assert_eq!(
        lockout.record(who, false, at(0), strict),
        SignIn::LockedOut {
            until_ms: 5 * 60 * 1_000
        }
    );
    // A lockout already running keeps the end it was given, whatever the store sets next.
    let lenient = LockoutPolicy::of(&published(serde_json::json!({ "lockout_minutes": 1 })));
    assert_eq!(
        lockout.record(who, true, at(2 * 60 * 1_000), lenient),
        SignIn::LockedOut {
            until_ms: 5 * 60 * 1_000
        }
    );
}

#[test]
fn no_published_number_switches_the_lockout_off() {
    for fields in [
        serde_json::json!({ "lockout_attempts": 0, "lockout_minutes": 0 }),
        serde_json::json!({ "lockout_attempts": -5, "lockout_minutes": -5 }),
        serde_json::json!({ "lockout_attempts": 1_000_000, "lockout_minutes": 1_000_000 }),
    ] {
        assert_eq!(
            LockoutPolicy::of(&published(fields.clone())),
            usual(),
            "{fields} reads as the defaults"
        );
    }
    assert_eq!(usual().max_failures, MAX_FAILURES);
    assert_eq!(usual().lockout, std::time::Duration::from_secs(5 * 60));
}

#[test]
fn the_default_window_is_the_registers_thirty_minutes() {
    use super::DEFAULT_SIGN_IN_IDLE_TIMEOUT;
    use pos_proto::session::DEFAULT_SIGN_IN_IDLE_TIMEOUT_MINUTES;

    assert_eq!(
        DEFAULT_SIGN_IN_IDLE_TIMEOUT.as_secs(),
        u64::from(DEFAULT_SIGN_IN_IDLE_TIMEOUT_MINUTES) * 60
    );
}

/// The store's live configuration, as the config-pull loop swaps it.
#[derive(Default)]
struct LiveSettings(std::sync::Mutex<pos_proto::session::PublishedSession>);

impl LiveSettings {
    fn publish(&self, fields: serde_json::Value) {
        *self.0.lock().expect("lock") = published(fields);
    }
}

impl super::SessionSettingsSource for LiveSettings {
    fn session_settings(&self) -> pos_proto::session::PublishedSession {
        *self.0.lock().expect("lock")
    }
}

#[test]
fn the_sign_in_window_is_the_stores_then_the_fallback_and_follows_a_publish() {
    use super::Sessions;
    use pos_proto::ids::DeviceId;
    use std::sync::Arc;
    use std::time::Duration;

    let live = Arc::new(LiveSettings::default());
    // Built on a fallback of an hour, as a local file that sets one builds it.
    let sessions = Sessions {
        fallback_idle_timeout: Duration::from_secs(60 * 60),
        ..Sessions::new()
    }
    .following(Arc::<LiveSettings>::clone(&live));
    let device = DeviceId::new(Ulid::from_u128(0xD));
    let alice = EmployeeId::new(Ulid::from_u128(1));
    let minute = 60 * 1_000;
    block_on(sessions.sign_in(device, alice, at(0))).expect("no registry");

    // The node sets nothing: the fallback holds.
    assert_eq!(sessions.idle_timeout(), Duration::from_secs(60 * 60));
    assert_eq!(sessions.employee_for(device, at(59 * minute)), Some(alice));

    // The store publishes ten minutes: the next check uses it, with no restart.
    live.publish(serde_json::json!({ "sign_in_idle_timeout_minutes": 10 }));
    assert_eq!(sessions.idle_timeout(), Duration::from_secs(10 * 60));
    assert_eq!(
        sessions.employee_for(device, at(10 * minute - 1)),
        Some(alice)
    );
    assert_eq!(sessions.employee_for(device, at(10 * minute)), None);

    // A window outside the bounds is no window: the fallback holds again.
    live.publish(serde_json::json!({ "sign_in_idle_timeout_minutes": 0 }));
    assert_eq!(sessions.idle_timeout(), Duration::from_secs(60 * 60));
}

/// Drives a future on a current-thread runtime. `Sessions`' write paths are async because they
/// may reach a registry; with none composed they never actually suspend, so one poll is enough
/// and the test needs no timing.
fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("build a current-thread runtime")
        .block_on(future)
}

#[test]
fn a_device_signs_one_employee_in_and_out() {
    use super::Sessions;
    use pos_proto::ids::DeviceId;

    let sessions = Sessions::new();
    let device = DeviceId::new(Ulid::from_u128(0xD));
    let alice = EmployeeId::new(Ulid::from_u128(1));
    let bao = EmployeeId::new(Ulid::from_u128(2));
    let now = at(1_000);

    assert_eq!(
        sessions.employee_for(device, now),
        None,
        "nobody is signed in yet"
    );

    block_on(sessions.sign_in(device, alice, now)).expect("no registry, so no failure");
    assert_eq!(sessions.employee_for(device, now), Some(alice));

    // Signing another employee in replaces the first — one person per device.
    block_on(sessions.sign_in(device, bao, now)).expect("no registry, so no failure");
    assert_eq!(sessions.employee_for(device, now), Some(bao));

    block_on(sessions.sign_out(device)).expect("no registry, so no failure");
    assert_eq!(sessions.employee_for(device, now), None);
    // Signing out an already-signed-out device is a no-op, not a panic.
    block_on(sessions.sign_out(device)).expect("no registry, so no failure");
}

#[test]
fn a_device_idle_past_the_window_is_reported_signed_out() {
    // The mitigation the durable sign-in decision rests on (ADR-0091): a till carried off while
    // signed in as a manager stops being that manager once it goes quiet.
    use super::{DEFAULT_SIGN_IN_IDLE_TIMEOUT, Sessions};
    use pos_proto::ids::DeviceId;

    let sessions = Sessions::new();
    let device = DeviceId::new(Ulid::from_u128(0xD));
    let alice = EmployeeId::new(Ulid::from_u128(1));
    let signed_in_at = at(1_000_000);
    block_on(sessions.sign_in(device, alice, signed_in_at)).expect("no registry");

    let window_ms = i64::try_from(DEFAULT_SIGN_IN_IDLE_TIMEOUT.as_millis()).expect("fits");
    let inside = at(signed_in_at.as_milliseconds_since_epoch() + window_ms - 1);
    let outside = at(signed_in_at.as_milliseconds_since_epoch() + window_ms);

    assert_eq!(sessions.employee_for(device, inside), Some(alice));
    assert_eq!(
        sessions.employee_for(device, outside),
        None,
        "at the window it has expired: the boundary is closed, not open"
    );

    // A touch inside the window moves it, so a device in use never expires.
    sessions.touch(device, inside);
    let extended = at(inside.as_milliseconds_since_epoch() + window_ms - 1);
    assert_eq!(
        sessions.employee_for(device, extended),
        Some(alice),
        "a device that is being used does not go idle"
    );
}

#[test]
fn touching_an_unsigned_device_creates_nothing() {
    // Otherwise a touch would be a way to sign a device in without a PIN.
    use super::Sessions;
    use pos_proto::ids::DeviceId;

    let sessions = Sessions::new();
    let device = DeviceId::new(Ulid::from_u128(0xD));
    assert!(
        !sessions.touch(device, at(1_000)),
        "nothing to flush, because nothing was created"
    );
    assert_eq!(sessions.employee_for(device, at(1_000)), None);
}

#[test]
fn concurrent_requests_from_one_device_never_expire_each_other() {
    // The till sends several reads at once after signing in. With the clock read before the
    // lock, one of them could lose the lock to a later one that moved `last_seen_at` past its
    // instant, see time run backwards and be refused `403` — on a busy box that left Paid in
    // and Paid out disabled for the shift. `admit` and `employee_now` read the clock inside
    // the lock, so a clock that only moves forwards never expires a sign-in.
    use super::Sessions;
    use pos_proto::ids::DeviceId;
    use std::sync::atomic::{AtomicI64, Ordering};

    const THREADS: usize = 8;
    const CALLS: usize = 2_000;

    let sessions = Sessions::new();
    let device = DeviceId::new(Ulid::from_u128(0xD));
    let alice = EmployeeId::new(Ulid::from_u128(1));
    block_on(sessions.sign_in(device, alice, at(1_000_000))).expect("no registry");
    // A clock that only moves forwards, one millisecond per read, shared by every thread.
    let ticks = AtomicI64::new(1_000_001);
    let clock = || at(ticks.fetch_add(1, Ordering::SeqCst));

    let refused = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..THREADS)
            .map(|worker| {
                let (sessions, clock) = (&sessions, &clock);
                scope.spawn(move || {
                    (0..CALLS)
                        .filter(|call| {
                            if (worker + call) % 2 == 0 {
                                sessions.admit(device, clock).is_none()
                            } else {
                                sessions.employee_now(device, clock).is_none()
                            }
                        })
                        .count()
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().expect("worker finished"))
            .sum::<usize>()
    });
    assert_eq!(
        refused, 0,
        "a forward-only clock refused {refused} requests"
    );
}

#[test]
fn admit_touches_only_a_live_sign_in_and_still_fails_closed() {
    use super::{DEFAULT_SIGN_IN_IDLE_TIMEOUT, Sessions};
    use pos_proto::ids::DeviceId;

    let sessions = Sessions::new();
    let device = DeviceId::new(Ulid::from_u128(0xD));
    let alice = EmployeeId::new(Ulid::from_u128(1));
    // Admitting an unsigned device creates nothing.
    assert_eq!(sessions.admit(device, || at(1_000)), None);
    assert_eq!(sessions.employee_for(device, at(1_000)), None);

    block_on(sessions.sign_in(device, alice, at(1_000_000))).expect("no registry");
    let window_ms = i64::try_from(DEFAULT_SIGN_IN_IDLE_TIMEOUT.as_millis()).expect("fits");
    let inside = at(1_000_000 + window_ms - 1);
    let admission = sessions
        .admit(device, || inside)
        .expect("inside the window");
    assert_eq!(admission.employee_id, alice);
    assert_eq!(admission.now, inside);
    assert!(!admission.flush_due, "no registry, so nothing to flush");
    // The admission moved `last_seen_at`, so the window now runs from `inside`.
    let extended = at(inside.as_milliseconds_since_epoch() + window_ms - 1);
    assert_eq!(sessions.employee_now(device, || extended), Some(alice));

    // A clock that really went backwards still expires the sign-in, and touches nothing.
    assert_eq!(sessions.admit(device, || at(1_000_000)), None);
    assert_eq!(sessions.employee_now(device, || at(1_000_000)), None);
    assert_eq!(sessions.employee_for(device, inside), Some(alice));
}

#[test]
fn a_clock_that_jumps_cannot_hold_a_session_open() {
    // The SNTP probe measures and never corrects, so the host clock is what this reads and a
    // daemon or a person can step it either way. Both directions must expire rather than extend.
    use super::{DEFAULT_SIGN_IN_IDLE_TIMEOUT, has_gone_idle};

    let last_seen = at(1_000_000);
    // Backwards: `now` is before the stored instant.
    assert!(
        has_gone_idle(last_seen, at(500_000), DEFAULT_SIGN_IN_IDLE_TIMEOUT),
        "a clock that went backwards must not read as just-seen"
    );
    // Forwards past the window.
    assert!(has_gone_idle(
        last_seen,
        at(9_000_000),
        DEFAULT_SIGN_IN_IDLE_TIMEOUT
    ));
    // Inside the window, unchanged.
    assert!(!has_gone_idle(
        last_seen,
        at(1_000_001),
        DEFAULT_SIGN_IN_IDLE_TIMEOUT
    ));
    // A timeout too large to compare is a misconfiguration, not a licence never to expire.
    assert!(has_gone_idle(
        last_seen,
        at(1_000_001),
        core::time::Duration::from_secs(u64::MAX / 1_000)
    ));
}
