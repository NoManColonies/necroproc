//! The committed schema copy (§15 phase 2: a `.schema.json` in-repo for YAML
//! LSP mapping) must never drift from the DTOs — this test regenerates the
//! schema in memory and compares byte-for-byte.

use necroproc::config;

/// The repo copy, read at compile time.
const COMMITTED: &str = include_str!("../necroproc.schema.json");

#[test]
fn committed_schema_matches_the_dtos() {
    let generated = config::schema_json();
    assert!(
        COMMITTED == generated,
        "necroproc.schema.json is stale — refresh the repo copy:\n  cargo run -- schema\n  cp {} necroproc.schema.json",
        necroproc::util::paths::schema_path().display(),
    );
}
