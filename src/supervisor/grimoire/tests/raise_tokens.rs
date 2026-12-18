//! The birth tokens' pins (the file law's child file): the
//! request/claim/retract license pair the raise drive consumes —
//! one token per requester, a rival's retraction stripping only its
//! own.

use super::*;

/// CONCURRENT BIRTH-CLAIM RETRACTION: two racing `request_raise` callers
/// seat independent tokens; the first caller losing `claim_spawn` and
/// calling `retract_raise` must never strip the winner's token before
/// `take_raise_request`.
#[test]
fn concurrent_request_raise_retraction_never_strips_a_rivals_token() {
    let grimoire = grimoire_from_yaml(TWO_PROCESSES);
    let name = ProcessName::new("postgres");

    let t1 = grimoire.request_raise(&name);
    let t2 = grimoire.request_raise(&name);
    // First claimant loses `claim_spawn` and retracts its own token.
    grimoire.retract_raise(&name, &t1);
    // Second claimant won — the drive MUST still see a seated license.
    assert!(
        grimoire.take_raise_request(&name),
        "winner's birth token survives rival's retraction"
    );
    assert!(
        !grimoire.take_raise_request(&name),
        "take_raise_request consumes the slot once"
    );

    // Retracting the sole claimant clears the slot cleanly.
    let t3 = grimoire.request_raise(&name);
    grimoire.retract_raise(&name, &t3);
    assert!(!grimoire.take_raise_request(&name));
    drop(t2);
}
