//! The classifier's teeth: the transient set judges by errno, the
//! walk finds the io error whatever the wrap depth, and a chain with
//! no io error at its bottom is never transient (silence is not an
//! invitation to retry).

use super::is_transient;
use super::is_transient_io;
use anyhow::anyhow;

#[test]
fn the_transient_errnos_are_the_load_family() {
    for errno in [libc::EINTR, libc::EAGAIN, libc::ENOMEM, libc::ENXIO] {
        let error = std::io::Error::from_raw_os_error(errno);
        assert!(
            is_transient_io(&error),
            "errno {errno} is the load family — the retry owes it an ask"
        );
    }
}

#[test]
fn the_real_refusals_die_at_once() {
    for errno in [libc::EACCES, libc::ENOENT, libc::ENODEV, libc::EMFILE] {
        let error = std::io::Error::from_raw_os_error(errno);
        assert!(
            !is_transient_io(&error),
            "errno {errno} is a real refusal — no retry may mask it"
        );
    }
}

#[test]
fn the_walk_finds_the_io_error_down_the_chain() {
    let wrapped = anyhow::Error::new(std::io::Error::from_raw_os_error(libc::ENXIO))
        .context("the pty machinery refused");
    assert!(is_transient(&wrapped), "ENXIO at the bottom is transient");
    let refused = anyhow::Error::new(std::io::Error::from_raw_os_error(libc::EACCES))
        .context("the pty machinery refused");
    assert!(!is_transient(&refused), "EACCES at the bottom refuses");
}

#[test]
fn a_chain_without_an_io_error_is_never_transient() {
    assert!(!is_transient(&anyhow!("no io error anywhere in here")));
}
