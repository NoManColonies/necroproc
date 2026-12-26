//! The lint's pins: the address vocabulary, the comment exemption,
//! the unknown-key silence — and the absence species: an instruction
//! declaring no `cwd` warns, each explicit preset on itself, the
//! taught declarations silent.

use std::path::Path;

fn lint(text: &str, file: &Path) -> Vec<super::Deprecation> {
    super::lint(text, file, None)
}

#[test]
fn a_nested_alias_names_its_process_and_hook() {
    // The second pre-spawn hook carries the old key: the address is
    // the config's own vocabulary — process, hook voice, hook number,
    // no bare container keys — and the message names the key.
    let text = "\
processes:
  - name: api
    cwd: .
    pre_spawn:
      - cmd: /bin/true
      - cmd: /bin/true
        stdout_as_env_bequest: true
    postmortem:
      - cmd: /bin/true
        stdout_as_env_bequest: false
";
    let found = lint(text, Path::new("/rig/necroproc.yaml"));
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].address, "process 'api' pre-spawn hook #2");
    assert_eq!(found[0].file, Path::new("/rig/necroproc.yaml"));
    assert!(found[0].message.contains("`stdout_as_env_bequest`"));
    assert!(found[0].message.contains("`stdout_piped_to: env_bequest`"));
    // The postmortem voice numbers too, and the `false` sighting gets
    // the same row (the table is key-shaped, not value-shaped).
    assert_eq!(found[1].address, "process 'api' postmortem hook #1");
}

#[test]
fn a_sighting_renders_address_message_file() {
    let found = lint(
        "\
processes:
  - name: api
    cwd: .
    pre_spawn:
      - cmd: /bin/true
        stdout_as_env_bequest: true
",
        Path::new("/rig/necroproc.yaml"),
    );
    assert_eq!(found.len(), 1, "{found:?}");
    let rendered = found[0].to_string();
    assert_eq!(
        rendered,
        "process 'api' pre-spawn hook #1: `stdout_as_env_bequest` is \
         deprecated — write `stdout_piped_to: env_bequest` instead (the \
         old key's `false` was the default `screen`) (/rig/necroproc.yaml)",
        "{rendered}"
    );
}

#[test]
fn a_comment_mention_is_never_a_sighting() {
    // THE VALUE LAW'S POINT: comments are gone before the lint reads —
    // a mention in prose flags nothing.
    let text = "\
# stdout_as_env_bequest is deprecated, do not write it
processes:
  - name: api # nor here: stdout_as_env_bequest
    cmd: /bin/true
    cwd: .
";
    assert!(lint(text, Path::new("/rig/necroproc.yaml")).is_empty());
}

#[test]
fn keys_outside_the_hooks_still_speak_an_honest_address() {
    // The lint is not a validator: a table key anywhere in the tree is
    // a sighting, addressed by the levels that name it (an unshaped
    // level contributes its key). Unknown keys stay silent — none of
    // the lint's business.
    let text = "\
server:
  rows: 24
  stdout_as_env_bequest: true
processes:
  - name: api
    cmd: /bin/true
    cwd: .
    not_a_key_at_all: 7
";
    let found = lint(text, Path::new("/rig/necroproc.yaml"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].address, "server");
}

#[test]
fn a_text_that_does_not_parse_lints_to_nothing() {
    // The typed parse owns broken configs; the lint stays out of it.
    let text = "processes: [ this: never : closes";
    assert!(lint(text, Path::new("/rig/necroproc.yaml")).is_empty());
}

#[test]
fn a_process_without_cwd_warns_in_its_own_address() {
    // THE ABSENCE: the implicit default — `name`, `cmd`, no presets —
    // is one sighting at the process's own address, the words
    // teaching the declaration (the anchor's hazard, the file's own
    // directory, the quoted tilde and the daemon's `$HOME`).
    let text = "\
processes:
  - name: api
    cmd: /bin/true
";
    let found = lint(text, Path::new("/rig/necroproc.yaml"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].address, "process 'api'");
    assert!(found[0].message.contains("where `PWD` points"), "{found:?}");
    assert!(
        found[0]
            .message
            .contains("this file's own directory unless a layer above rewrites it"),
        "{found:?}"
    );
    assert!(found[0].message.contains("\"~\""), "{found:?}");
    assert!(found[0].message.contains("$HOME"), "{found:?}");
    // `cwd: .` IS a declaration: the same text, declared, is silent.
    let declared = "\
processes:
  - name: api
    cmd: /bin/true
    cwd: .
";
    assert!(lint(declared, Path::new("/rig/necroproc.yaml")).is_empty());
}

#[test]
fn each_explicit_preset_is_judged_on_its_own_cwd() {
    // THE SHAPED PRESET LEVEL: with explicit presets the process is
    // not judged — each variant is, at its own address. The second
    // preset is the cwd-less one; a NAMELESS variant reads `#N`.
    let text = "\
processes:
  - name: api
    presets:
      - name: dev
        cmd: /bin/true
        cwd: .
      - name: prod
        cmd: /bin/true
";
    let found = lint(text, Path::new("/rig/necroproc.yaml"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].address, "process 'api' preset 'prod'");
    let nameless = "\
processes:
  - name: api
    presets:
      - name: dev
        cmd: /bin/true
        cwd: .
      - cmd: /bin/true
";
    let found = lint(nameless, Path::new("/rig/necroproc.yaml"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].address, "process 'api' #2");
}

#[test]
fn a_null_or_empty_cwd_reads_as_unset() {
    // THE UNSET WRITINGS: a bare colon, an explicit null and the
    // empty string are all no declaration — one sighting each.
    for (line, label) in [
        ("    cwd:\n", "a bare colon"),
        ("    cwd: null\n", "an explicit null"),
        ("    cwd: \"\"\n", "the empty string"),
    ] {
        let text = format!("processes:\n  - name: api\n    cmd: /bin/true\n{line}");
        let found = lint(&text, Path::new("/rig/necroproc.yaml"));
        assert_eq!(found.len(), 1, "{label}: {found:?}");
        assert_eq!(found[0].address, "process 'api'", "{label}");
    }
}

#[test]
fn hooks_and_the_other_levels_are_never_judged() {
    // THE JUDGEMENT'S REACH: hooks default to the process's own cwd
    // (their `cwd` is their own — never this species), and no other
    // level of the tree is judged at all. The declaring process keeps
    // the whole fixture silent.
    let text = "\
server:
  rows: 24
processes:
  - name: api
    cmd: /bin/true
    cwd: .
    pre_spawn:
      - cmd: /bin/true
    postmortem:
      - cmd: /bin/true
";
    assert!(lint(text, Path::new("/rig/necroproc.yaml")).is_empty());
}

#[test]
fn every_taught_form_is_a_declaration_and_a_bare_tilde_is_null() {
    // THE TAUGHT FORMS, BOTH DIRECTIONS: `.`, the quoted `"~"` and
    // `$HOME` each silence the advisory — and a bare `~` warns, its
    // message carrying the quote that fixes it: what the warning
    // suggests silences it.
    for line in ["cwd: .", "cwd: \"~\"", "cwd: $HOME"] {
        let text = format!("processes:\n  - name: api\n    cmd: /bin/true\n    {line}\n");
        assert!(
            lint(&text, Path::new("/rig/necroproc.yaml")).is_empty(),
            "{line} is a declaration"
        );
    }
    let bare = "processes:\n  - name: api\n    cmd: /bin/true\n    cwd: ~\n";
    let found = lint(bare, Path::new("/rig/necroproc.yaml"));
    assert_eq!(found.len(), 1, "a bare ~ is YAML's null: {found:?}");
    assert_eq!(found[0].address, "process 'api'");
    assert!(found[0].message.contains("\"~\""), "{found:?}");
    assert!(found[0].message.contains("$HOME"), "{found:?}");
}

#[test]
fn an_env_file_sighting_is_addressed_at_every_level() {
    // THE ROW: `env_file` is deprecated for `env_files` — one sighting
    // wherever it sits, addressed by the levels that name it: the
    // process's own address, the shaped preset level (117's gift),
    // and the numbered pre-spawn hook.
    let text = "
processes:
  - name: api
    cwd: .
    env_file: ./one.env
    presets:
      - name: dev
        cmd: /bin/true
        cwd: .
        env_file: ./two.env
        pre_spawn:
          - cmd: /bin/true
            env_file: ./three.env
        on_restart:
          - cmd: /bin/true
            env_file: ./four.env
        on_healthy:
          - cmd: /bin/true
            env_file: ./five.env
";
    let found = lint(text, Path::new("/rig/necroproc.yaml"));
    assert_eq!(found.len(), 5, "{found:?}");
    assert_eq!(found[0].address, "process 'api'");
    assert_eq!(found[1].address, "process 'api' preset 'dev'");
    assert_eq!(
        found[2].address,
        "process 'api' preset 'dev' pre-spawn hook #1"
    );
    assert_eq!(
        found[3].address,
        "process 'api' preset 'dev' on-restart hook #1"
    );
    assert_eq!(
        found[4].address,
        "process 'api' preset 'dev' on-healthy hook #1"
    );
    for sighting in &found {
        assert!(
            sighting
                .message
                .contains("`env_file` is deprecated — write `env_files:`"),
            "the row teaches the new key: {sighting:?}"
        );
        assert!(
            sighting.message.contains("`{path, optional, prefix}`"),
            "{sighting:?}"
        );
    }
}

/// THE TOMBSTONE'S ROW (127.2): a `scrollback` sighting under
/// `[server]` is addressed at its level and teaches the new key — the
/// byte budget and its spellings.
#[test]
fn a_scrollback_sighting_is_addressed_at_the_server_and_teaches_the_budget() {
    let text = "\
server:
  socket: /tmp/s.sock
  scrollback: 1000
processes: []
";
    let found = lint(text, Path::new("/rig/necroproc.yaml"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].address, "server");
    assert_eq!(
        found[0].message,
        "`scrollback` is deprecated — it no longer sets anything; write \
         `scrollback_capacity:` (a byte count: `\"2MiB\"`, `\"512KiB\"` or a \
         bare number)",
        "{found:?}"
    );
    // The new key is no sighting at all.
    let taught = "\
server:
  socket: /tmp/s.sock
  scrollback_capacity: 2MiB
processes: []
";
    assert!(lint(taught, Path::new("/rig/necroproc.yaml")).is_empty());
}
