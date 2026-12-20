//! The `secret` verbs: create, delete, list and migrate.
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
use crate::wire::SecretReference;
use crate::wire::SecretReferencesResponse;
use crate::wire::WalkReceipt;

const CUTOVER: &str = "Stop older writers first. Migration immediately removes verified originals; older binaries will lose access. Each legacy entry may prompt.";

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

/// `secret create <NAME> [--force] [--restart]`: store a value under
/// the name. An existing name asks first at a terminal (`Confirm`,
/// default no; `--force` is the answer without asking) — a pipe
/// cannot answer, so without `--force` it refuses. Then one line: the
/// name, created. THE UPDATE'S TAIL: only an existing name's
/// overwrite is an update — it queries the daemon for the value's
/// readers and offers the batch restart ([`offer_batch_restart`]); a
/// fresh create never queries.
pub async fn create(
    name: String,
    force: bool,
    restart: bool,
    config: Option<&Path>,
    glyphs: &'static Glyphs,
) -> Result<(), Error> {
    check_name(&name)?;
    secret::install_store()?;
    let previous = match secret::prepare(&name)? {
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
            let secret::Create::Ready(previous) = secret::prepare(&name)? else {
                return Err(VerdictSnafu {
                    message: "store changed; retry migration".to_owned(),
                }
                .build());
            };
            previous
        }
    };
    let existed = previous.is_some();
    if existed && !force {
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
            if !overwrite {
                let mut out = anstream::stdout();
                return emit(
                    &mut out,
                    format!("secret {name} left unchanged\n").as_bytes(),
                );
            }
        } else {
            return Err(VerdictSnafu {
                message: format!(
                    "a secret named {name} already exists — pass --force to overwrite it"
                ),
            }
            .build());
        }
    }
    let value = if stdin().is_terminal() {
        prompt_value(&name)?
    } else {
        piped_value()?
    };
    let mut approved = None;
    if cfg!(target_os = "macos") && existed {
        if let Some((client, walkers)) = offer_batch_restart(&name, restart, config).await? {
            let ticket: [u8; 32] = client
                .post_json(&format!("/secrets/{name}/approve"), &walkers)
                .await?;
            approved = Some((client, ticket));
        } else {
            crate::owner::authenticate(format!("Replace secret {name}"))
                .await
                .map_err(|message| VerdictSnafu { message }.build())?;
        }
    }
    secret::set(&name, value, previous)?;
    let mut out = anstream::stdout();
    emit(&mut out, format!("secret {name} created\n").as_bytes())?;
    if let Some((client, ticket)) = approved {
        let route = format!("/secrets/{name}/restart");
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
    } else if existed
        && !cfg!(target_os = "macos")
        && let Some((client, walkers)) = offer_batch_restart(&name, restart, config).await?
    {
        restart_readers(client, walkers, glyphs).await?;
    }
    Ok(())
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
    name: &str,
    restart: bool,
    config: Option<&Path>,
) -> Result<Option<(crate::rpc::Client, Vec<ProcessName>)>, Error> {
    let Some(client) = probe(config).await? else {
        no_daemon("no restarts were asked")?;
        return Ok(None);
    };
    let route = format!("/secrets/{name}/references");
    let reply: SecretReferencesResponse = match client.get_json(&route).await {
        Ok(reply) => reply,
        Err(ClientError::Api { status: 404, .. }) => {
            let mut out = anstream::stdout();
            emit(
                &mut out,
                Styles::STYLED
                    .note_line("the daemon predates the references route — no restarts were asked")
                    .as_bytes(),
            )?;
            return Ok(None);
        }
        Err(error) => return Err(error.into()),
    };
    let riders = rider_rows(&reply.references);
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
    for process in &walkers {
        let route = format!("/processes/{process}/restart");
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

/// `secret delete <NAME>`: remove the credential. Missing is the
/// styled warning — the `NotFound` voice's own words, one source —
/// and a clean exit (as written: a warning, never a refusal). No
/// prompt.
pub async fn delete(name: String) -> Result<(), Error> {
    check_name(&name)?;
    secret::install_store()?;
    match secret::delete(&name) {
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
