//! The lint's pins: the address vocabulary, the comment exemption,
//! the unknown-key silence.

use super::lint;
use std::path::Path;

#[test]
fn a_nested_alias_names_its_process_and_hook() {
    // The second pre-spawn hook carries the old key: the address is
    // the config's own vocabulary — process, hook voice, hook number,
    // no bare container keys — and the message names the key.
    let text = "\
processes:
  - name: api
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
