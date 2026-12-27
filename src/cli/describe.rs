//! `describe` — the agentic verb: the catalog's Markdown self-description
//! on stdout. Daemon-backed (the family connect law: `cli::connect`
//! SUMMONS a cold daemon, so a bare describe works with nothing running);
//! the facts are the daemon's CURRENT truth — `GET /describe`, sync
//! included. One route serves all; a NAME filters client-side (an
//! unknown name refuses — the themed error line, exit failure).
//!
//! Plain Markdown: `# Processes` then `# Tasks`, each with `## name`
//! entries in payload order. Processes carry Pin/Unpin and a `### preset`
//! section per explicit preset. Tasks show positional parameters and
//! Exec/Abort/Inspect. Prose is verbatim. Empty sections and absent
//! bullets disappear; an empty catalog prints nothing, exit 0.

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
use crate::wire::ParameterDescription;
use crate::wire::PresetDescription;
use crate::wire::ProcessDescription;
use crate::wire::TaskDescription;

/// `describe [NAME]` — fetch the catalog's self-description, filter to
/// one process or task when named, render the markdown face, print it.
pub async fn describe(mut name: Option<String>, config: Option<&Path>) -> Result<(), Error> {
    let client = connect(config).await?;
    super::workspace::resolve(&client, name.as_mut_slice()).await?;
    warn_version_mismatch(&client, config, "describe");
    let response: DescribeResponse = client.get_json("/describe").await?;
    let rendered = render(&select(response, name.as_deref())?);
    let mut out = stdout();
    emit(&mut out, rendered.as_bytes())
}

/// Names are unique across both lists.
fn select(mut response: DescribeResponse, name: Option<&str>) -> Result<DescribeResponse, Error> {
    if let Some(name) = name {
        let target = response
            .naming
            .resolve(name)
            .map_err(|message| VerdictSnafu { message }.build())?;
        response.processes.retain(|p| p.name == target);
        response.tasks.retain(|t| t.name == target);
        if response.processes.is_empty() && response.tasks.is_empty() {
            return Err(VerdictSnafu {
                message: format!("no such process or task: {name}"),
            }
            .build());
        }
    }
    Ok(response)
}

fn render(response: &DescribeResponse) -> String {
    // A workspace can contain spaces. Keep each example's NAME one
    // shell argument while preserving the literal catalog headings.
    let operand = |name: &ProcessName| {
        let name = response.naming.operand(name).to_string();
        if name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_./-".contains(&c))
        {
            name
        } else {
            format!("'{}'", name.replace('\'', "'\\''"))
        }
    };
    let mut out = String::new();
    if !response.processes.is_empty() {
        out.push_str("# Processes\n");
    }
    for process in &response.processes {
        render_process(&mut out, process, &operand(&process.name));
    }
    if !response.tasks.is_empty() {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str("# Tasks\n");
    }
    for task in &response.tasks {
        render_task(&mut out, task, &operand(&task.name));
    }
    out
}

fn render_task(out: &mut String, task: &TaskDescription, name: &str) {
    out.push_str(&format!("\n## {}\n\n", task.name));
    code_bullet(out, "Command", &task.command);
    let mut exec = format!("necroproc exec {name}");
    let mut parameters = Vec::new();
    for parameter in &task.parameters {
        let (label, slot) = match parameter {
            ParameterDescription::Required { name } => {
                (format!("`{name}` (required)"), format!("<{name}>"))
            }
            ParameterDescription::Optional { name, default } => {
                let label = match default {
                    Some(value) => format!("`{name}` (optional, default: `{value}`)"),
                    None => format!("`{name}` (optional)"),
                };
                (label, format!("[{name}]"))
            }
            ParameterDescription::Wildcard { name } => {
                (format!("`{name}` (wildcard)"), format!("[{name}...]"))
            }
        };
        parameters.push(label);
        exec.push(' ');
        exec.push_str(&slot);
    }
    names_bullet(out, "Parameters", parameters.iter().map(String::as_str));
    names_bullet(
        out,
        "Dependencies",
        task.depends_on.iter().map(ProcessName::as_str),
    );
    names_bullet(
        out,
        "Categories",
        task.categories.iter().map(CategoryName::as_str),
    );
    names_bullet(out, "Secrets", task.secrets.iter().map(String::as_str));
    code_bullet(out, "Exec", &exec);
    code_bullet(out, "Abort", &format!("necroproc abort {name}"));
    code_bullet(out, "Inspect", &format!("necroproc inspect {name}"));
}

/// One process's block: the header, then its body — the bullets
/// (Summary, Description, Categories, Command, Dependencies, Secrets
/// — absent ones skipped), the control pair (Pin/Unpin — EVERY
/// process speaks them), `Presets` when explicit presets exist, and a
/// `### preset` section per explicit preset. The control pair keeps every block's
/// body non-empty; the walk's separator (one blank line) never doubles.
fn render_process(out: &mut String, process: &ProcessDescription, operand: &str) {
    out.push_str("\n## ");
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
    control_bullets(&mut body, operand);
    if !process.presets.is_empty() {
        names_bullet(
            &mut body,
            "Presets",
            process.presets.iter().map(|preset| preset.name.as_str()),
        );
    }
    for preset in &process.presets {
        render_preset(&mut body, operand, preset);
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
    out.push_str("### ");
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
/// process-level only, never inside a `###` section.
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

    fn processes(processes: Vec<ProcessDescription>) -> String {
        render(&DescribeResponse {
            naming: Default::default(),
            processes,
            tasks: vec![],
        })
    }

    /// A bare process: nothing but its name and controls.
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

        let rendered = processes(vec![process]);
        assert_eq!(
            rendered,
            "# Processes\n\n## api\n\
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

        let rendered = processes(vec![process]);
        assert_eq!(
            rendered,
            "# Processes\n\n## api\n\
             \n\
             - **Dependencies:** postgres\n\
             - **Secrets:** db-pass, api-token\n\
             - **Pin:** `necroproc pin api`\n\
             - **Unpin:** `necroproc unpin api`\n\
             - **Presets:** staging\n\
             \n\
             ### staging\n\
             \n\
             - **Command:** `cargo run --bin api`\n\
             - **Secrets:** staging-db\n\
             - **Pin:** `necroproc pin api --preset staging`\n"
        );
    }

    /// THE MULTI-PRESET FACE — the byte-pinned contract: the top speaks
    /// the default-pin preset's prose (deliberately duplicating its
    /// `###` section), the top command stays absent, a sparse section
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

        let rendered = processes(vec![process]);
        assert_eq!(
            rendered,
            "# Processes\n\n## api\n\
             \n\
             - **Summary:** The staging variant.\n\
             - **Categories:** backend\n\
             - **Pin:** `necroproc pin api`\n\
             - **Unpin:** `necroproc unpin api`\n\
             - **Presets:** dev, staging\n\
             \n\
             ### dev\n\
             \n\
             - **Command:** `cargo run --bin api`\n\
             - **Pin:** `necroproc pin api --preset dev`\n\
             \n\
             ### staging\n\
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
        let rendered = processes(vec![process]);
        assert_eq!(
            rendered,
            "# Processes\n\n## api\n\n\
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
        let rendered = processes(vec![api, web]);
        assert_eq!(
            rendered,
            "# Processes\n\n## api\n\
             \n\
             - **Pin:** `necroproc pin api`\n\
             - **Unpin:** `necroproc unpin api`\n\
             \n\
             ## web\n\
             \n\
             - **Pin:** `necroproc pin web`\n\
             - **Unpin:** `necroproc unpin web`\n",
            "the payload's order, blank-line separated, one trailing newline"
        );

        let rendered = processes(vec![]);
        assert_eq!(rendered, "", "an empty catalog renders nothing");
    }

    fn task() -> TaskDescription {
        TaskDescription {
            name: ProcessName::new("migrate"),
            command: "run $BIN".into(),
            parameters: vec![],
            depends_on: vec![],
            categories: vec![],
            secrets: vec![],
        }
    }

    #[test]
    fn task_parameters_and_controls_follow_declaration_order() {
        use ParameterDescription::*;
        let mut migration = task();
        migration.parameters = vec![
            Required { name: "db".into() },
            Optional {
                name: "schema".into(),
                default: Some("public".into()),
            },
            Optional {
                name: "table".into(),
                default: None,
            },
            Wildcard {
                name: "files".into(),
            },
        ];
        migration.depends_on.push(ProcessName::new("postgres"));
        migration.categories.push(CategoryName::new("data"));
        migration.secrets.push("prod/db".into());
        assert_eq!(
            render(&DescribeResponse {
                naming: Default::default(),
                processes: vec![],
                tasks: vec![migration]
            }),
            "# Tasks\n\n## migrate\n\n\
             - **Command:** `run $BIN`\n\
             - **Parameters:** `db` (required), `schema` (optional, default: `public`), `table` (optional), `files` (wildcard)\n\
             - **Dependencies:** postgres\n\
             - **Categories:** data\n\
             - **Secrets:** prod/db\n\
             - **Exec:** `necroproc exec migrate <db> [schema] [table] [files...]`\n\
             - **Abort:** `necroproc abort migrate`\n\
             - **Inspect:** `necroproc inspect migrate`\n"
        );
    }

    #[test]
    fn the_name_filter_picks_one_and_the_unknown_refuses() {
        let mut web = described("web");
        web.command = Some("npm run dev".to_owned());
        let api = described("api");
        let response = DescribeResponse {
            naming: Default::default(),
            processes: vec![api.clone(), web.clone()],
            tasks: vec![task()],
        };

        let picked = |name| render(&select(response.clone(), name).unwrap());
        assert_eq!(picked(Some("web")), processes(vec![web.clone()]));
        let tasks = "# Tasks\n\n## migrate\n\n\
                     - **Command:** `run $BIN`\n\
                     - **Exec:** `necroproc exec migrate`\n\
                     - **Abort:** `necroproc abort migrate`\n\
                     - **Inspect:** `necroproc inspect migrate`\n";
        assert_eq!(picked(Some("migrate")), tasks);
        assert_eq!(
            picked(None),
            format!("{}\n{tasks}", processes(vec![api, web]))
        );

        let verdict = select(response, Some("ghost"));
        let err = verdict.expect_err("the unknown name refuses");
        assert!(
            err.to_string().contains("no such process or task: ghost"),
            "{err}"
        );
    }

    /// DEFERRED BULLETS: `- **Deferred:** true` prints on an
    /// implicit-default deferred process and on each deferred `### preset`
    /// section, and is omitted whenever `deferred` is `false`.
    #[test]
    fn deferred_bullet_renders_only_when_true_on_process_and_presets() {
        let mut sidecar = described("sidecar");
        sidecar.command = Some("node sidecar.js".to_owned());
        sidecar.deferred = true;
        assert_eq!(
            processes(vec![sidecar]),
            "# Processes\n\n## sidecar\n\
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
            processes(vec![worker]),
            "# Processes\n\n## worker\n\
             \n\
             - **Pin:** `necroproc pin worker`\n\
             - **Unpin:** `necroproc unpin worker`\n\
             - **Presets:** bg, fg\n\
             \n\
             ### bg\n\
             \n\
             - **Command:** `node bg.js`\n\
             - **Deferred:** true\n\
             - **Pin:** `necroproc pin worker --preset bg`\n\
             \n\
             ### fg\n\
             \n\
             - **Command:** `node fg.js`\n\
             - **Pin:** `necroproc pin worker --preset fg`\n"
        );
    }
}
