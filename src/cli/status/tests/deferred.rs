//! `status` render pins for `deferred: true` processes and presets:
//! - implicit-default deferred process renders dim `· deferred` on its
//!   own row;
//! - explicit-preset process renders dim `· deferred` on the preset row
//!   (`[name] · selected · default · deferred`), NOT duplicated on its
//!   own full-block header row;
//! - bare one-liner reference to a deferred process renders dim
//!   `· deferred`.

use super::*;

#[test]
fn implicit_default_deferred_process_renders_dim_deferred_marker() {
    let mut app = summary("app", State::Alive);
    app.pinned = true;
    app.depends_on = vec![ProcessName::new("sidecar")];

    let mut sidecar = summary("sidecar", State::Summoning);
    sidecar.deferred = true;

    let plain = render(
        &snapshot(vec![app.clone(), sidecar.clone()]),
        &Glyphs::ASCII,
        &Styles::PLAIN,
    );
    assert_eq!(
        plain,
        "2 processes — 1 healthy · 1 in transit\n\
         \n\
         * ● app · alive\n\
         └─ ○ sidecar · summoning · deferred\n"
    );

    // Styled render carries `styles.fact` (dim `\x1b[2m`) on `deferred`.
    let styled_out = render(
        &snapshot(vec![app, sidecar]),
        &Glyphs::ASCII,
        &Styles::STYLED,
    );
    assert!(
        styled_out.contains(" · \u{1b}[2mdeferred\u{1b}[0m"),
        "deferred marker renders in dim fact style: {styled_out:?}"
    );
}

#[test]
fn explicit_preset_renders_deferred_on_preset_row_and_bare_one_liner() {
    let mut app = summary("app", State::Alive);
    app.pinned = true;
    app.depends_on = vec![ProcessName::new("worker")];

    let mut worker = summary("worker", State::Alive);
    worker.pinned = true;
    worker.active_preset = Some(PresetName::new("bg"));
    worker.default_pin_preset = PresetName::new("bg");
    worker.deferred = true;
    worker.presets = vec![
        PresetSummary {
            name: PresetName::new("bg"),
            depends_on: Vec::new(),
            deferred: true,
        },
        PresetSummary {
            name: PresetName::new("fg"),
            depends_on: Vec::new(),
            deferred: false,
        },
    ];

    let plain = render(&snapshot(vec![app, worker]), &Glyphs::ASCII, &Styles::PLAIN);
    assert_eq!(
        plain,
        "2 processes — 2 healthy\n\
         \n\
         * ● app · alive\n\
         └─ ● worker ↩ · alive · [bg] · deferred\n\
         * ● worker · alive\n\
         ├─ [bg] · selected · default · deferred\n\
         └─ [fg]\n",
        "bare one-liner wears `· deferred`; explicit full block retires it to `[bg] · selected · default · deferred`"
    );
}
