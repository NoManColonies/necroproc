//! `describe` — the agentic verb: the catalog's Markdown self-description
//! on stdout. Daemon-backed (the family connect law: `cli::connect`
//! SUMMONS a cold daemon, so a bare describe works with nothing running);
//! the facts are the daemon's CURRENT truth — `GET /describe`, sync
//! included. One route serves all; a NAME filters client-side (an
//! unknown name refuses — the themed error line, exit failure).
//!
//! The markdown prints PLAIN (agent-parseable text: no theme, no
//! glyphs — the styled voice stays for the error line only). The face:
//! a `# name` block per process with labeled bullets (`Summary`,
//! `Description`, `Categories`, the backticked `Command`, `Dependencies`,
//! the backticked control pair `Pin`/`Unpin` — how the process is raised
//! and lowered — and `Presets`, flat, when explicit presets exist), a
//! `## preset` section beneath per explicit preset, each carrying its
//! own `--preset` pin form. Absent fields and empty lists skip their
//! bullets; values ride VERBATIM (the config author speaks markdown
//! already — no escaping); the payload's own order is preserved; an
//! empty catalog prints nothing, exit 0.

use std::io::stdout;
use std::path::Path;

use super::connect;
use super::emit;
use super::warn_version_mismatch;
use crate::entity::CategoryName;
use crate::entity::ProcessName;
use crate::error::cli::Error;
use crate::error::cli::VerdictSnafu;
use crate::wire::DescribeResponse;
use crate::wire::PresetDescription;
use crate::wire::ProcessDescription;

/// `describe [NAME]` — fetch the catalog's self-description, filter to
/// one process when a name rides, render the markdown face, print it.
/// The whole verb is one read; the daemon it wakes stays standing.
pub async fn describe(name: Option<String>, config: Option<&Path>) -> Result<(), Error> {
    let client = connect(config).await?;
    warn_version_mismatch(&client, config, "describe");
    let response: DescribeResponse = client.get_json("/describe").await?;
    let rendered = render(select(&response, name.as_deref())?);
    let mut out = stdout();
    emit(&mut out, rendered.as_bytes())
}

/// The name filter: no name walks the whole payload (its own order);
/// a name picks its one process; an unknown name refuses — the same
/// words the daemon's own 404s speak (`no such process: …`), carried
/// to `main`'s themed error line.
fn select<'a>(
    response: &'a DescribeResponse,
    name: Option<&str>,
) -> Result<Vec<&'a ProcessDescription>, Error> {
    match name {
        None => Ok(response.processes.iter().collect()),
        Some(name) => match response.processes.iter().find(|p| p.name.as_str() == name) {
            Some(process) => Ok(vec![process]),
            None => Err(VerdictSnafu {
                message: format!("no such process: {name}"),
            }
            .build()),
        },
    }
}

/// The markdown face: one `# name` block per process, blank-line
/// separated, the payload's order kept. Ends with a single newline
/// (the last bullet's) — an empty catalog renders the empty string.
fn render<'a>(processes: impl IntoIterator<Item = &'a ProcessDescription>) -> String {
    let mut out = String::new();
    for (index, process) in processes.into_iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        render_process(&mut out, process);
    }
    out
}

/// One process's block: the header, then its body — the bullets
/// (Summary, Description, Categories, Command, Dependencies, Secrets
/// — absent ones skipped), the control pair (Pin/Unpin — EVERY
/// process speaks them), `Presets` when explicit presets exist, and a
/// `## preset` section per explicit preset. The control pair keeps every block's
/// body non-empty; the walk's separator (one blank line) never doubles.
fn render_process(out: &mut String, process: &ProcessDescription) {
    out.push_str("# ");
    out.push_str(process.name.as_str());
    out.push('\n');
    let mut body = String::new();
    prose_bullet(&mut body, "Summary", process.summary.as_deref());
    prose_bullet(&mut body, "Description", process.description.as_deref());
    names_bullet(
        &mut body,
        "Categories",
        process.categories.iter().map(CategoryName::as_str),
    );
    if let Some(command) = process.command.as_deref() {
        code_bullet(&mut body, "Command", command);
    }
    names_bullet(
        &mut body,
        "Dependencies",
        process.depends_on.iter().map(ProcessName::as_str),
    );
    // THE SECRET NAMES (132): the keychain names alone — never the
    // env var names, never a value.
    names_bullet(
        &mut body,
        "Secrets",
        process.secrets.iter().map(String::as_str),
    );
    if process.deferred {
        prose_bullet(&mut body, "Deferred", Some("true"));
    }
    control_bullets(&mut body, process.name.as_str());
    if !process.presets.is_empty() {
        names_bullet(
            &mut body,
            "Presets",
            process.presets.iter().map(|preset| preset.name.as_str()),
        );
    }
    for preset in &process.presets {
        render_preset(&mut body, process.name.as_str(), preset);
    }
    if !body.is_empty() {
        out.push('\n');
        out.push_str(&body);
    }
}

/// One preset's section: the header, then its bullets — a preset
/// always has its launch line, so the body never runs empty. The tail
/// bullet is the section's own `--preset` pin form (the verb's
/// selection flag; the process's bare `Pin` bullet never carries it).
fn render_preset(out: &mut String, process: &str, preset: &PresetDescription) {
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str("## ");
    out.push_str(preset.name.as_str());
    out.push('\n');
    let mut body = String::new();
    prose_bullet(&mut body, "Summary", preset.summary.as_deref());
    prose_bullet(&mut body, "Description", preset.description.as_deref());
    code_bullet(&mut body, "Command", &preset.command);
    names_bullet(
        &mut body,
        "Dependencies",
        preset.depends_on.iter().map(ProcessName::as_str),
    );
    names_bullet(
        &mut body,
        "Secrets",
        preset.secrets.iter().map(String::as_str),
    );
    if preset.deferred {
        prose_bullet(&mut body, "Deferred", Some("true"));
    }
    code_bullet(
        &mut body,
        "Pin",
        &format!("necroproc pin {process} --preset {}", preset.name.as_str()),
    );
    if !body.is_empty() {
        out.push('\n');
        out.push_str(&body);
    }
}

/// The control pair — how the process is raised and lowered, backticked
/// as one spawnable line each. The bare `pin <name>` is always valid
/// (every process has a resolvable default-pin preset — explicit or
/// first-in-list); `unpin <name>` takes no preset at all, so it rides
/// process-level only, never inside a `##` section.
fn control_bullets(out: &mut String, process: &str) {
    code_bullet(out, "Pin", &format!("necroproc pin {process}"));
    code_bullet(out, "Unpin", &format!("necroproc unpin {process}"));
}

/// A prose bullet — VERBATIM: no trimming, no escaping.
fn prose_bullet(out: &mut String, label: &str, value: Option<&str>) {
    if let Some(value) = value {
        out.push_str("- **");
        out.push_str(label);
        out.push_str(":** ");
        out.push_str(value);
        out.push('\n');
    }
}

/// A backticked bullet — code, by the markdown's own law, so an agent
/// reads it as ONE spawnable line. The launch line (`Command`) and the
/// control pair (`Pin`, `Unpin`) speak through it.
fn code_bullet(out: &mut String, label: &str, value: &str) {
    out.push_str("- **");
    out.push_str(label);
    out.push_str(":** `");
    out.push_str(value);
    out.push_str("`\n");
}

/// A name-list bullet — the payload's order, comma-space joined; an
/// empty list skips the bullet entirely.
fn names_bullet<'a>(out: &mut String, label: &str, names: impl Iterator<Item = &'a str>) {
    let mut names = names.peekable();
    if names.peek().is_none() {
        return;
    }
    out.push_str("- **");
    out.push_str(label);
    out.push_str(":** ");
    for (index, name) in names.enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(name);
    }
    out.push('\n');
}

/// The markdown face's pins — byte-for-byte per shape.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::PresetName;

    /// A bare process: nothing but its name — every bullet skipped.
    fn described(name: &str) -> ProcessDescription {
        ProcessDescription {
            name: ProcessName::new(name),
            summary: None,
            description: None,
            categories: Vec::new(),
            command: None,
            depends_on: Vec::new(),
            secrets: Vec::new(),
            deferred: false,
            presets: Vec::new(),
        }
    }

    /// A bare preset: its name and its always-present launch line.
    fn preset(name: &str, command: &str) -> PresetDescription {
        PresetDescription {
            name: PresetName::new(name),
            summary: None,
            description: None,
            command: command.to_owned(),
            depends_on: Vec::new(),
            secrets: Vec::new(),
            deferred: false,
        }
    }

    /// THE FULL IMPLICIT-DEFAULT FACE: every bullet speaks, in the
    /// bullet order, the launch line backticked, the lists joined —
    /// and the control pair speaks the bare forms (an implicit-default
    /// process has no explicit presets: no Presets bullet, no sections).
    #[test]
    fn the_full_implicit_default_face() {
        let mut process = described("api");
        process.summary = Some("Short summary of the process.".to_owned());
        process.description = Some("Longer description.".to_owned());
        process.categories = vec![CategoryName::new("backend"), CategoryName::new("api")];
        process.command = Some("cargo run --bin api -- --port 8080".to_owned());
        process.depends_on = vec![ProcessName::new("postgres"), ProcessName::new("redis")];

        let rendered = render(&[process]);
        assert_eq!(
            rendered,
            "# api\n\
             \n\
             - **Summary:** Short summary of the process.\n\
             - **Description:** Longer description.\n\
             - **Categories:** backend, api\n\
             - **Command:** `cargo run --bin api -- --port 8080`\n\
             - **Dependencies:** postgres, redis\n\
             - **Pin:** `necroproc pin api`\n\
             - **Unpin:** `necroproc unpin api`\n"
        );
    }

    /// THE SECRET NAMES (132): the bullet rides after Dependencies —
    /// the keychain names alone, joined — and an empty list skips it
    /// (the other pins' silence proves the skip). The preset's
    /// section carries its own list.
    #[test]
    fn the_secrets_bullet_speaks_the_names_alone() {
        let mut process = described("api");
        process.depends_on = vec![ProcessName::new("postgres")];
        process.secrets = vec![String::from("db-pass"), String::from("api-token")];
        let mut staging = preset("staging", "cargo run --bin api");
        staging.secrets = vec![String::from("staging-db")];
        process.presets = vec![staging];

        let rendered = render(&[process]);
        assert_eq!(
            rendered,
            "# api\n\
             \n\
             - **Dependencies:** postgres\n\
             - **Secrets:** db-pass, api-token\n\
             - **Pin:** `necroproc pin api`\n\
             - **Unpin:** `necroproc unpin api`\n\
             - **Presets:** staging\n\
             \n\
             ## staging\n\
             \n\
             - **Command:** `cargo run --bin api`\n\
             - **Secrets:** staging-db\n\
             - **Pin:** `necroproc pin api --preset staging`\n"
        );
    }

    /// THE MULTI-PRESET FACE — the byte-pinned contract: the top speaks
    /// the default-pin preset's prose (deliberately duplicating its
    /// `##` section), the top command stays absent, a sparse section
    /// skips its absent bullets, the payload's order rules — and the
    /// control surface rides: the flat `Presets` bullet (payload order,
    /// comma-joined), the bare pair at the process level, each section
    /// carrying its own `--preset` pin at its tail.
    #[test]
    fn the_multi_preset_face() {
        let mut process = described("api");
        process.summary = Some("The staging variant.".to_owned());
        process.categories = vec![CategoryName::new("backend")];

        let mut staging = preset("staging", "cargo run --bin api --release");
        staging.summary = Some("The staging variant.".to_owned());
        staging.depends_on = vec![ProcessName::new("postgres")];
        let dev = preset("dev", "cargo run --bin api");
        // The resolved map's own order (name-sorted) carries through.
        process.presets = vec![dev, staging];

        let rendered = render(&[process]);
        assert_eq!(
            rendered,
            "# api\n\
             \n\
             - **Summary:** The staging variant.\n\
             - **Categories:** backend\n\
             - **Pin:** `necroproc pin api`\n\
             - **Unpin:** `necroproc unpin api`\n\
             - **Presets:** dev, staging\n\
             \n\
             ## dev\n\
             \n\
             - **Command:** `cargo run --bin api`\n\
             - **Pin:** `necroproc pin api --preset dev`\n\
             \n\
             ## staging\n\
             \n\
             - **Summary:** The staging variant.\n\
             - **Command:** `cargo run --bin api --release`\n\
             - **Dependencies:** postgres\n\
             - **Pin:** `necroproc pin api --preset staging`\n"
        );
    }

    /// THE AS-WRITTEN LAW rides the backtick unharmed: an inline `$VAR`
    /// is the config author's words, never escaped, never expanded —
    /// and the control pair's own backticks never touch it.
    #[test]
    fn the_command_rides_verbatim() {
        let mut process = described("api");
        process.command = Some("cargo run --bin $BIN -- --port $PORT".to_owned());
        let rendered = render(&[process]);
        assert_eq!(
            rendered,
            "# api\n\n\
             - **Command:** `cargo run --bin $BIN -- --port $PORT`\n\
             - **Pin:** `necroproc pin api`\n\
             - **Unpin:** `necroproc unpin api`\n"
        );
    }

    /// Describe-all walks the payload's own order, blocks blank-line
    /// separated — even the sparsest process speaks its control pair
    /// (no block is a bare header anymore); the empty catalog renders
    /// nothing at all.
    #[test]
    fn the_walk_keeps_the_payloads_order_and_the_empty_catalog_renders_nothing() {
        let web = described("web");
        let api = described("api");
        let rendered = render([&api, &web]);
        assert_eq!(
            rendered,
            "# api\n\
             \n\
             - **Pin:** `necroproc pin api`\n\
             - **Unpin:** `necroproc unpin api`\n\
             \n\
             # web\n\
             \n\
             - **Pin:** `necroproc pin web`\n\
             - **Unpin:** `necroproc unpin web`\n",
            "the payload's order, blank-line separated, one trailing newline"
        );

        let rendered = render(Vec::<&ProcessDescription>::new());
        assert_eq!(rendered, "", "an empty catalog renders nothing");
    }

    /// The name filter: no name walks all; a name picks its one block
    /// (by name — never by seat); an unknown name refuses with the
    /// daemon's own words.
    #[test]
    fn the_name_filter_picks_one_and_the_unknown_refuses() {
        let mut web = described("web");
        web.command = Some("npm run dev".to_owned());
        let api = described("api");
        let response = DescribeResponse {
            processes: vec![api, web],
        };

        let picked = select(&response, Some("web")).expect("the named pick answers");
        let names: Vec<_> = picked.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["web"], "the one block, alone");

        let all = select(&response, None).expect("the nameless walk answers");
        assert_eq!(all.len(), 2, "no name walks the whole payload");

        let verdict = select(&response, Some("ghost"));
        let err = verdict.expect_err("the unknown name refuses");
        assert!(
            err.to_string().contains("no such process: ghost"),
            "the daemon's own words: {err}"
        );
    }

    /// DEFERRED BULLETS: `- **Deferred:** true` prints on an
    /// implicit-default deferred process and on each deferred `## preset`
    /// section, and is omitted whenever `deferred` is `false`.
    #[test]
    fn deferred_bullet_renders_only_when_true_on_process_and_presets() {
        let mut sidecar = described("sidecar");
        sidecar.command = Some("node sidecar.js".to_owned());
        sidecar.deferred = true;
        assert_eq!(
            render(&[sidecar]),
            "# sidecar\n\
             \n\
             - **Command:** `node sidecar.js`\n\
             - **Deferred:** true\n\
             - **Pin:** `necroproc pin sidecar`\n\
             - **Unpin:** `necroproc unpin sidecar`\n"
        );

        let mut worker = described("worker");
        let mut bg = preset("bg", "node bg.js");
        bg.deferred = true;
        let fg = preset("fg", "node fg.js");
        worker.presets = vec![bg, fg];
        assert_eq!(
            render(&[worker]),
            "# worker\n\
             \n\
             - **Pin:** `necroproc pin worker`\n\
             - **Unpin:** `necroproc unpin worker`\n\
             - **Presets:** bg, fg\n\
             \n\
             ## bg\n\
             \n\
             - **Command:** `node bg.js`\n\
             - **Deferred:** true\n\
             - **Pin:** `necroproc pin worker --preset bg`\n\
             \n\
             ## fg\n\
             \n\
             - **Command:** `node fg.js`\n\
             - **Pin:** `necroproc pin worker --preset fg`\n"
        );
    }
}
