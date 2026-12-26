//! The `secret` verbs. Transfer uses versioned JSON; create reads one value.
//! The store installs at the verb's head
//! and the value never touches the wire. The value's two doors: stdin
//! a terminal types it once (dialoguer's `Password`, the empty
//! refused by the prompt itself); stdin a pipe IS the value (read to
//! EOF, one trailing newline trimmed, the empty refused). dialoguer
//! refuses a non-terminal itself (`NotConnected`) — the path is
//! chosen on stdin's own TTY-ness, never assumed. THE VALUE'S ONE
//! BUFFER: both doors hand back a [`Zeroizing`] String — read in
//! place, trimmed in place, never copied — and its drop wipes the
//! bytes (spare capacity included) on every path, the created one and
//! every refusal. The buffers of ours are the wipe's whole reach: the
//! store keeps its own copy and the keychain keeps the value — that
//! is a keychain's law, not ours. The faces speak plain English, one
//! line each, riding the emit law (a broken pipe is a quiet end); no
//! theme resolves — the one exception is the update's batch restart,
//! whose walks roll the throb face like any streamed verb's.

use std::io::IsTerminal;
use std::io::Read;
use std::io::stdin;
use std::path::Path;

use dialoguer::Confirm;
use dialoguer::MultiSelect;
use dialoguer::Password;
use snafu::prelude::*;
use zeroize::Zeroizing;

use super::emit;
use super::no_daemon;
use super::plural;
use super::probe;
use super::progress::pump_progress;
use super::throb;
use super::wrong_receipt;
use crate::cli::glyphs::Glyphs;
use crate::cli::style::Styles;
use crate::entity::ProcessName;
use crate::error::cli::Error;
use crate::error::cli::VerdictSnafu;
use crate::error::client::ClientError;
use crate::error::secret::IoSnafu;
use crate::error::secret::SecretError;
use crate::secret;
use crate::secret::Key;
use crate::wire::SecretReference;
use crate::wire::SecretReferencesResponse;
use crate::wire::WalkReceipt;

const CUTOVER: &str = "Stop older writers first. Migration immediately removes verified originals; older binaries will lose access. Each legacy entry may prompt.";

#[derive(Debug, PartialEq)]
enum ExportChoice {
    Explicit(String),
    Pick(Option<String>),
    Refuse,
}
fn export_choice(named: bool, namespace: Option<String>, terminal: bool) -> ExportChoice {
    if named {
        ExportChoice::Explicit(namespace.unwrap_or_else(secret::default_namespace))
    } else if terminal {
        ExportChoice::Pick(namespace)
    } else {
        ExportChoice::Refuse
    }
}
pub async fn export(namespace: Option<String>, mut names: Vec<String>) -> Result<(), Error> {
    let choice = export_choice(
        !names.is_empty(),
        namespace,
        stdin().is_terminal() && std::io::stderr().is_terminal(),
    );
    if choice == ExportChoice::Refuse {
        return Err(VerdictSnafu {
            message: "select secrets with --export NAME... when stdin or stderr is not a terminal"
                .to_owned(),
        }
        .build());
    }
    if let ExportChoice::Explicit(ns) | ExportChoice::Pick(Some(ns)) = &choice {
        check_namespace(ns)?;
    }
    for name in &names {
        check_name(name)?;
    }
    crate::owner::authenticate("Export secrets as plaintext".into())
        .await
        .map_err(|message| VerdictSnafu { message }.build())?;
    secret::install_store()?;
    let namespace = match choice {
        ExportChoice::Refuse => unreachable!(),
        ExportChoice::Explicit(ns) => ns,
        ExportChoice::Pick(requested) => {
            // Discover accounts without opening unrelated vaults. Drop all
            // values before the prompt and read the selection fresh afterward.
            let namespace = if let Some(ns) = requested {
                ns
            } else {
                let spaces = secret::namespaces()?;
                match spaces.as_slice() {
                    [] => return Ok(()),
                    [only] => only.clone(),
                    _ => {
                        let Some(i) = dialoguer::Select::new()
                            .with_prompt("Namespace to export")
                            .items(spaces.iter().map(|s| s.escape_debug()))
                            .default(0)
                            .interact_opt()
                            .map_err(|error| {
                                VerdictSnafu {
                                    message: format!("could not select namespace: {error}"),
                                }
                                .build()
                            })?
                        else {
                            return Ok(());
                        };
                        spaces[i].clone()
                    }
                }
            };
            let displayed = secret::names_in(&namespace)?;
            if displayed.is_empty() {
                if namespace == secret::DEFAULT {
                    return Ok(());
                }
                return Err(VerdictSnafu {
                    message: format!("no namespace named {}", namespace.escape_debug()),
                }
                .build());
            }
            let selected = MultiSelect::new()
                .with_prompt("Secrets to export (Space to toggle, Enter to confirm)")
                // Legacy names can contain terminal controls.
                .items(displayed.iter().map(|name| name.escape_debug()))
                .interact_opt()
                .map_err(|error| {
                    VerdictSnafu {
                        message: format!("could not select secrets: {error}"),
                    }
                    .build()
                })?
                .unwrap_or_default();
            if selected.is_empty() {
                return Ok(());
            }
            names = selected.into_iter().map(|i| displayed[i].clone()).collect();
            namespace
        }
    };
    let bytes = secret::export(&namespace, names)?;
    emit(&mut std::io::stdout().lock(), &bytes)
}

pub async fn import(
    file: Option<std::path::PathBuf>,
    force: bool,
    restart: bool,
    config: Option<&Path>,
    glyphs: &'static Glyphs,
) -> Result<(), Error> {
    // A pipe is payload only. Never let trailing bytes answer a prompt.
    let input: Box<dyn Read> = match file {
        Some(path) => Box::new(std::fs::File::open(path).context(IoSnafu)?),
        None if stdin().is_terminal() => {
            return Err(VerdictSnafu {
                message: "pipe vault JSON or use --file".to_owned(),
            }
            .build());
        }
        None => Box::new(stdin().lock()),
    };
    // Allow whitespace and expanded Unicode escapes without reallocating.
    const MAX_INPUT: usize = 512 * 1024;
    let mut raw = Zeroizing::new(String::with_capacity(MAX_INPUT + 1));
    input
        .take((MAX_INPUT + 1) as u64)
        .read_to_string(&mut raw)
        .context(IoSnafu)?;
    if raw.len() > MAX_INPUT {
        return Err(VerdictSnafu {
            message: "secret import input exceeds 512 KiB".to_owned(),
        }
        .build());
    }
    let plan = secret::Import::prepare(raw)?;
    let conflicts = plan.conflicts();
    for name in &conflicts {
        if !confirm_replace(&name.to_string(), force)? {
            return emit(
                &mut anstream::stdout(),
                b"import declined; no secrets imported\n",
            );
        }
    }
    store_and_restart(
        &conflicts,
        restart,
        config,
        glyphs,
        "secrets imported\n".into(),
        || Ok(plan.commit()?),
    )
    .await
}

fn run_migration() -> Result<(), Error> {
    let removed = secret::migrate()?;
    emit(
        &mut anstream::stdout(),
        format!("verified and removed {removed} legacy entries\n").as_bytes(),
    )
}

pub async fn migrate() -> Result<(), Error> {
    secret::install_store()?;
    emit(&mut anstream::stderr(), format!("{CUTOVER}\n").as_bytes())?;
    run_migration()
}

/// `secret create <NAME> [-n NS] [--force] [--restart]`: store a value under
/// the name. An existing name asks first at a terminal (`Confirm`,
/// default no; `--force` is the answer without asking) — a pipe
/// cannot answer, so without `--force` it refuses. Then one line: the
/// name, created. THE UPDATE'S TAIL: only an existing name's
/// overwrite is an update — it queries the daemon for the value's
/// readers and offers the batch restart ([`offer_batch_restart`]); a
/// fresh create never queries.
pub async fn create(
    namespace: String,
    name: String,
    force: bool,
    restart: bool,
    config: Option<&Path>,
    glyphs: &'static Glyphs,
) -> Result<(), Error> {
    check_name(&name)?;
    check_namespace(&namespace)?;
    let key = Key { namespace, name };
    let name = key.to_string();
    secret::install_store()?;
    let previous = match secret::prepare(&key)? {
        secret::Create::Ready(previous) => previous,
        secret::Create::Migrate => {
            if !stdin().is_terminal() {
                return Err(VerdictSnafu {
                    message: "run `necroproc secret migrate` before piping a value".to_owned(),
                }
                .build());
            }
            let accepted = Confirm::new()
                .with_prompt(format!("{CUTOVER} Migrate now?"))
                .default(false)
                .interact()
                .map_err(|_| {
                    VerdictSnafu {
                        message: "migration cancelled".to_owned(),
                    }
                    .build()
                })?;
            if !accepted {
                return emit(
                    &mut anstream::stdout(),
                    b"migration declined; nothing written\n",
                );
            }
            run_migration()?;
            let secret::Create::Ready(previous) = secret::prepare(&key)? else {
                return Err(VerdictSnafu {
                    message: "store changed; retry migration".to_owned(),
                }
                .build());
            };
            previous
        }
    };
    let existed = previous.is_some();
    if existed && !confirm_replace(&name, force)? {
        return emit(
            &mut anstream::stdout(),
            format!("secret {name} left unchanged\n").as_bytes(),
        );
    }
    let value = if stdin().is_terminal() {
        prompt_value(&name)?
    } else {
        piped_value()?
    };
    let conflicts = if existed {
        std::slice::from_ref(&key)
    } else {
        &[]
    };
    store_and_restart(
        conflicts,
        restart,
        config,
        glyphs,
        format!("secret {name} created\n"),
        || Ok(secret::set(&key, value, previous)?),
    )
    .await
}

fn confirm_replace(name: &str, force: bool) -> Result<bool, Error> {
    if !force {
        if stdin().is_terminal() {
            let overwrite = Confirm::new()
                .with_prompt(format!(
                    "a secret named {name} already exists — overwrite it?"
                ))
                .default(false)
                .interact()
                .map_err(|error| {
                    VerdictSnafu {
                        message: format!("could not ask to overwrite: {error}"),
                    }
                    .build()
                })?;
            return Ok(overwrite);
        } else {
            return Err(VerdictSnafu {
                message: format!(
                    "a secret named {name} already exists — pass --force to overwrite it"
                ),
            }
            .build());
        }
    }
    Ok(true)
}

async fn store_and_restart(
    names: &[Key],
    restart: bool,
    config: Option<&Path>,
    glyphs: &'static Glyphs,
    status: String,
    write: impl FnOnce() -> Result<(), Error>,
) -> Result<(), Error> {
    let mut approved = None;
    if cfg!(target_os = "macos") && !names.is_empty() {
        if let Some((client, walkers)) = offer_batch_restart(names, restart, config).await? {
            let route = secret_route(&names[0], "approve");
            let ticket: [u8; 32] = if names.len() == 1 {
                client.post_json(&route, &walkers).await?
            } else {
                let batch: Vec<_> = names.iter().map(|key| &key.name).collect();
                client
                    .post_json(
                        &route,
                        &serde_json::json!({"names":batch,"targets":walkers}),
                    )
                    .await?
            };
            approved = Some((client, ticket));
        } else {
            crate::owner::authenticate(format!(
                "Replace secret {}",
                secret::labels(names).join(", ")
            ))
            .await
            .map_err(|message| VerdictSnafu { message }.build())?;
        }
    }
    write()?;
    let mut out = anstream::stdout();
    emit(&mut out, status.as_bytes())?;
    if let Some((client, ticket)) = approved {
        let route = secret_route(&names[0], "restart");
        let mut stream = client.post_sse(&route, &ticket).await?;
        let receipt = pump_progress(
            &mut stream,
            &client,
            "restart",
            &route,
            &mut out,
            Styles::STYLED,
            throb::roll(glyphs.spinners),
        )
        .await?;
        let WalkReceipt::Revive(reply) = receipt else {
            return Err(wrong_receipt(&route));
        };
        for process in reply.kicked {
            emit(
                &mut out,
                format!("restarted {}\n", process.as_str()).as_bytes(),
            )?;
        }
    } else if !names.is_empty()
        && !cfg!(target_os = "macos")
        && let Some((client, walkers)) = offer_batch_restart(names, restart, config).await?
    {
        restart_readers(client, walkers, glyphs).await?;
    }
    Ok(())
}

fn secret_route(key: &Key, action: &str) -> String {
    let mut route = format!("/secrets/{}/{action}", encoded(&key.name));
    if key.namespace != secret::DEFAULT {
        route.push_str("?namespace=");
        route.push_str(&encoded(&key.namespace));
    }
    route
}
fn encoded(name: &str) -> String {
    let mut path = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_') {
            path.push(char::from(byte));
        } else {
            use std::fmt::Write;
            write!(path, "%{byte:02X}").unwrap();
        }
    }
    path
}

/// THE ROTATED VALUE WALKS ITS READERS. The probe first (ONE health
/// probe, NO summon, NO retry — nothing listening, nothing asked; the
/// daemon-less law stands), then the references GET. The riders are
/// the query's rows with the excluded rests OUT — idle / banished /
/// crashed / deps-failed, read at query time; `dying` and every
/// transitional state ride in, a flip between query and walk riding
/// the walk's own refusal table. One walk per process (the
/// multi-preset rows dedup), name-sorted — the restart verb's own
/// rite per name, in order, fail fast: a refused walk ends the verb,
/// the earlier revivals standing. Every quiet door exits 0 — the
/// value landed, whatever the batch decided:
///
/// - nothing listening: the dim note, no ask;
/// - a 404 (an old daemon serves no references route): the same
///   quiet face, the route named;
/// - an empty rider list: silence (the created line stands alone);
/// - a pipe: the list printed (a script's currency), the batch
///   skipped — no ask is possible;
/// - the ask refused (the default no): the list stands printed, the
///   batch skipped.
///
/// `--restart` assumes yes. The value never rides the wire — only
/// the name does.
async fn offer_batch_restart(
    names: &[Key],
    restart: bool,
    config: Option<&Path>,
) -> Result<Option<(crate::rpc::Client, Vec<ProcessName>)>, Error> {
    let Some(client) = probe(config).await? else {
        no_daemon("no restarts were asked")?;
        return Ok(None);
    };
    let mut riders = Vec::new();
    for name in names {
        let route = secret_route(name, "references");
        let reply: SecretReferencesResponse = match client.get_json(&route).await {
            Ok(reply) => reply,
            Err(ClientError::Api { status: 404, .. }) => {
                let mut out = anstream::stdout();
                emit(
                    &mut out,
                    Styles::STYLED
                        .note_line(
                            "the daemon predates the references route — no restarts were asked",
                        )
                        .as_bytes(),
                )?;
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        };
        riders.extend(rider_rows(&reply.references));
    }
    riders.sort_by(|a, b| (&a.preset, &a.process).cmp(&(&b.preset, &b.process)));
    riders.dedup_by(|a, b| a.process == b.process && a.preset == b.preset);
    if riders.is_empty() {
        return Ok(None);
    }
    let walkers = walk_names(&riders);
    let mut out = anstream::stdout();
    for line in rider_lines(&walkers, &riders) {
        emit(&mut out, format!("{line}\n").as_bytes())?;
    }
    match batch_choice(restart, stdin().is_terminal()) {
        // A pipe cannot answer: the list stands printed, the batch
        // skipped.
        Choice::Skip => return Ok(None),
        Choice::Ask => {
            let count = walkers.len();
            let go = Confirm::new()
                .with_prompt(format!(
                    "restart {} process{} with the new value?",
                    count,
                    plural(count)
                ))
                .default(false)
                .interact()
                .map_err(|error| {
                    VerdictSnafu {
                        message: format!("could not ask to restart: {error}"),
                    }
                    .build()
                })?;
            if !go {
                return Ok(None);
            }
        }
        // `--restart` assumes yes.
        Choice::AssumeYes => {}
    }
    Ok(Some((client, walkers)))
}

async fn restart_readers(
    client: crate::rpc::Client,
    walkers: Vec<ProcessName>,
    glyphs: &'static Glyphs,
) -> Result<(), Error> {
    let mut out = anstream::stdout();
    let face = throb::roll(glyphs.spinners);
    let styles = Styles::STYLED;
    let snapshot: crate::wire::ProcessesSnapshot = client.get_json("/processes").await?;
    for process in &walkers {
        let name = snapshot.naming.operand(process);
        let route = format!("/processes/{}/restart", crate::wire::encoded(name.as_str()));
        let mut stream = client.post_sse(&route, &()).await?;
        let receipt = pump_progress(
            &mut stream,
            &client,
            "restart",
            &route,
            &mut out,
            styles,
            face,
        )
        .await?;
        let WalkReceipt::Restart(reply) = receipt else {
            return Err(wrong_receipt(&route));
        };
        emit(
            &mut out,
            styles.restarted_line(&reply.name, reply.attempt).as_bytes(),
        )?;
    }
    Ok(())
}

/// The batch's decision table (ruled): `--restart` assumes yes; a
/// terminal is asked, the default no; a pipe cannot answer — the
/// batch skips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    AssumeYes,
    Ask,
    Skip,
}

fn batch_choice(restart: bool, terminal: bool) -> Choice {
    if restart {
        Choice::AssumeYes
    } else if terminal {
        Choice::Ask
    } else {
        Choice::Skip
    }
}

/// The riders: the query's rows with the excluded rests OUT — idle,
/// banished, crashed, deps-failed (read at query time; `dying` and
/// every transitional state ride in). The rows keep the query's own
/// order (preset-major, name-sorted within).
fn rider_rows(rows: &[SecretReference]) -> Vec<SecretReference> {
    rows.iter()
        .filter(|row| row.rides_restart())
        .cloned()
        .collect()
}

/// One walk per process: the riders deduped, name-sorted — the
/// batch's order.
fn walk_names(riders: &[SecretReference]) -> Vec<ProcessName> {
    let mut names: Vec<ProcessName> = riders.iter().map(|row| row.process.clone()).collect();
    names.sort();
    names.dedup();
    names
}

/// The ask's list: one line per walker, the referencing presets
/// joined — `api (default, serve)`.
fn rider_lines(walkers: &[ProcessName], riders: &[SecretReference]) -> Vec<String> {
    walkers
        .iter()
        .map(|process| {
            let presets: Vec<String> = riders
                .iter()
                .filter(|row| &row.process == process)
                .map(|row| row.preset.to_string())
                .collect();
            format!("{process} ({})", presets.join(", "))
        })
        .collect()
}

/// `secret delete <NAME> [-n NS]`: remove the credential. Missing is the
/// styled warning — the `NotFound` voice's own words, one source —
/// and a clean exit (as written: a warning, never a refusal). No
/// prompt.
pub async fn delete(namespace: String, name: String) -> Result<(), Error> {
    check_name(&name)?;
    check_namespace(&namespace)?;
    let key = Key { namespace, name };
    let name = key.to_string();
    secret::install_store()?;
    match secret::delete(&key) {
        Ok(()) => {
            let mut out = anstream::stdout();
            emit(&mut out, format!("secret {name} deleted\n").as_bytes())
        }
        Err(error @ SecretError::NotFound { .. }) => {
            anstream::eprint!("{}", Styles::STYLED.warn_line(error));
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

/// `secret list`: the stored names, one per line, plain — a pipe's
/// currency. Empty prints nothing.
pub async fn list() -> Result<(), Error> {
    secret::install_store()?;
    let names = secret::list()?;
    let mut out = anstream::stdout();
    for name in &names {
        emit(&mut out, format!("{name}\n").as_bytes())?;
    }
    Ok(())
}

fn check_namespace(namespace: &str) -> Result<(), Error> {
    if namespace.is_empty() {
        return Err(VerdictSnafu {
            message: "a secret's namespace cannot be empty".to_owned(),
        }
        .build());
    }
    Ok(())
}

/// The name's one law of ours: non-empty. Everything past that is
/// the store's own refusal (its `Invalid` voice) — no charset law
/// of ours.
fn check_name(name: &str) -> Result<(), Error> {
    if name.is_empty() {
        return Err(VerdictSnafu {
            message: "a secret's name cannot be empty".to_owned(),
        }
        .build());
    }
    Ok(())
}

/// The terminal door: the value typed once, hidden — the empty
/// refused by the prompt itself. The buffer comes back wrapped: the
/// wipe is its drop.
fn prompt_value(name: &str) -> Result<Zeroizing<String>, Error> {
    Password::new()
        .with_prompt(format!("a value for secret {name}"))
        .interact()
        .map(Zeroizing::new)
        .map_err(|error| {
            VerdictSnafu {
                message: format!("could not read the secret: {error}"),
            }
            .build()
        })
}

/// The pipe door: stdin to EOF, one trailing newline trimmed — IN
/// PLACE, the trim's length cut off the buffer itself (a copy would
/// leave the raw bytes behind, unwiped) — the empty refused. The
/// buffer is wrapped BEFORE the read: even a failed read's partial
/// bytes live inside the wipe.
fn piped_value() -> Result<Zeroizing<String>, Error> {
    let mut raw = Zeroizing::new(String::new());
    stdin().read_to_string(&mut raw).context(IoSnafu)?;
    let trimmed = trim_trailing_newline(&raw).len();
    raw.truncate(trimmed);
    if raw.is_empty() {
        return Err(VerdictSnafu {
            message: "the piped secret is empty".to_owned(),
        }
        .build());
    }
    Ok(raw)
}

/// The pipe's trim: exactly ONE trailing newline comes off — a
/// shell's `echo` loses only the newline it added, and a value that
/// ENDS in a blank line keeps it. The `\r` rides along only as the
/// newline's own carriage half.
fn trim_trailing_newline(raw: &str) -> &str {
    match raw.strip_suffix('\n') {
        Some(without) => without.strip_suffix('\r').unwrap_or(without),
        None => raw,
    }
}

#[cfg(test)]
mod tests {
    use super::Choice;
    use super::SecretReference;
    use super::batch_choice;
    use super::check_name;
    use super::rider_lines;
    use super::rider_rows;
    use super::trim_trailing_newline;
    use super::walk_names;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::entity::State;

    /// A query row: the process/preset names free, the state named.
    fn row(process: &str, preset: &str, state: State) -> SecretReference {
        SecretReference {
            process: ProcessName::new(process),
            preset: PresetName::new(preset),
            state,
        }
    }

    /// The trim's pins: one newline, the CRLF pair, the already-raw
    /// value, the blank line kept, the lone newline emptied.
    #[test]
    fn the_pipe_trim_takes_one_trailing_newline() {
        assert_eq!(trim_trailing_newline("value\n"), "value");
        assert_eq!(trim_trailing_newline("value\r\n"), "value");
        assert_eq!(trim_trailing_newline("value"), "value");
        assert_eq!(trim_trailing_newline("value\n\n"), "value\n");
        assert_eq!(trim_trailing_newline("\n"), "");
        assert_eq!(trim_trailing_newline(""), "");
        assert_eq!(trim_trailing_newline("\r\n"), "");
    }

    #[test]
    fn export_selection_and_routes_keep_names_and_namespaces_separate() {
        use super::ExportChoice::*;
        use super::Key;
        use super::export_choice;
        use super::secret_route;
        for tty in [false, true] {
            assert_eq!(export_choice(true, None, tty), Explicit("default".into()));
            assert_eq!(
                export_choice(true, Some("prod".into()), tty),
                Explicit("prod".into())
            );
        }
        for ns in [None, Some("prod".into())] {
            assert_eq!(export_choice(false, ns.clone(), false), Refuse);
            assert_eq!(export_choice(false, ns.clone(), true), Pick(ns));
        }
        assert!(super::check_namespace("").is_err());
        assert_eq!(
            secret_route(&"a/b".into(), "references"),
            "/secrets/a%2Fb/references"
        );
        let key = Key {
            namespace: "a+b &".into(),
            name: "x/y".into(),
        };
        assert_eq!(
            secret_route(&key, "approve"),
            "/secrets/x%2Fy/approve?namespace=a%2Bb%20%26"
        );
    }

    /// The name's one law of ours.
    #[test]
    fn the_name_check_refuses_the_empty() {
        assert!(check_name("db-pass").is_ok());
        let error = check_name("").expect_err("the empty name refuses");
        assert!(error.to_string().contains("cannot be empty"), "{error}");
    }

    /// The riders' filter: the four rests out — idle, banished,
    /// crashed (whatever the reason), deps-failed — every
    /// transitional state in, `dying` named by the ruling.
    #[test]
    fn the_rider_filter_excludes_the_four_rests() {
        let rows = vec![
            row("api", "default", State::Idle),
            row("api", "default", State::Banished),
            row(
                "api",
                "default",
                State::Crashed(crate::entity::CrashReason::SpawnFailed),
            ),
            row("api", "default", State::DepsFailed),
            row("api", "default", State::Dying),
            row("api", "default", State::Alive),
            row("api", "default", State::Restarting),
            row("api", "default", State::Summoning),
        ];
        let riders = rider_rows(&rows);
        assert_eq!(
            riders.len(),
            4,
            "dying, alive, restarting, summoning ride: {riders:?}"
        );
        assert_eq!(riders[0].state, State::Dying);
        assert_eq!(riders[1].state, State::Alive);
        assert_eq!(riders[2].state, State::Restarting);
        assert_eq!(riders[3].state, State::Summoning);
    }

    /// The excluded set is read at query time — the walker's face is
    /// truth: an idle row EXISTS in the answer and the CLIENT's
    /// filter drops it. The verb's riders are the filtered rows; an
    /// all-rests query walks nothing, silently.
    #[test]
    fn an_all_rests_query_walks_nothing() {
        let rows = vec![
            row("api", "default", State::Idle),
            row("api", "default", State::Banished),
            row("api", "default", State::DepsFailed),
        ];
        let riders = rider_rows(&rows);
        assert!(riders.is_empty());
        assert!(walk_names(&riders).is_empty());
        assert!(rider_lines(&walk_names(&riders), &riders).is_empty());
    }

    /// One walk per process: the multi-preset rows dedup, name-sorted
    /// — and the ask's list speaks the presets joined.
    #[test]
    fn the_riders_dedup_to_one_walk_per_process() {
        let riders = vec![
            row("api", "default", State::Alive),
            row("web", "default", State::Alive),
            row("web", "serve", State::Alive),
        ];
        let walkers = walk_names(&riders);
        assert_eq!(
            walkers,
            vec![ProcessName::new("api"), ProcessName::new("web")]
        );
        let lines = rider_lines(&walkers, &riders);
        assert_eq!(lines, vec!["api (default)", "web (default, serve)"]);
    }

    /// The doors' decision table (ruled): `--restart` assumes yes
    /// whatever stdin is; a terminal is asked; a pipe skips.
    #[test]
    fn the_batch_table_rules_the_doors() {
        assert_eq!(batch_choice(true, true), Choice::AssumeYes);
        assert_eq!(batch_choice(true, false), Choice::AssumeYes);
        assert_eq!(batch_choice(false, true), Choice::Ask);
        assert_eq!(batch_choice(false, false), Choice::Skip);
    }
}
