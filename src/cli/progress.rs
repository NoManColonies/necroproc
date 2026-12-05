//! The streamed verbs' progress face: the pump over the walk's
//! progress stream, plain dim lines on stdout — the wire's own stage
//! words are the vocabulary.

use tokio_stream::StreamExt;

use super::emit;
use crate::cli::style::Styles;
use crate::error::cli::Error;
use crate::error::cli::VerdictSnafu;
use crate::error::client::StreamEndedSnafu;
use crate::rpc;
use crate::wire::WalkProgress;
use crate::wire::WalkReceipt;
use crate::wire::sse::PROGRESS_EVENT;

/// The streamed verb's raw pump: progress frames print as plain dim
/// lines (the wire's own stage words — the protocol doc is the
/// vocabulary's home) until the terminal lands. The receipt goes back
/// to the verb (its own reply DTO — the conclusion payload IS the
/// reply); a failure ends the verb on its verdict (the exit line,
/// non-zero). A stream that ends WITHOUT a terminal is the daemon
/// going dark mid-walk — the same story `tail` speaks.
pub(super) async fn pump_progress(
    stream: &mut rpc::sse::SseStream,
    route: &str,
    out: &mut anstream::Stdout,
    styles: Styles,
) -> Result<WalkReceipt, Error> {
    loop {
        let Some(event) = stream.next().await else {
            return Err(StreamEndedSnafu {
                route: route.to_owned(),
            }
            .build()
            .into());
        };
        let event = event?;
        if event.name != PROGRESS_EVENT {
            continue; // unknown names ride for forward compatibility
        }
        let frame: WalkProgress = serde_json::from_str(&event.data).map_err(|err| {
            VerdictSnafu {
                message: format!("the daemon sent a malformed progress frame: {err}"),
            }
            .build()
        })?;
        match frame {
            WalkProgress::Validated(targets) => {
                let names = targets
                    .iter()
                    .map(|name| name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                emit(
                    out,
                    styles.note_line(format!("validated: {names}")).as_bytes(),
                )?;
            }
            WalkProgress::Success(receipt) => return Ok(receipt),
            WalkProgress::Failure { reason, .. } => {
                return Err(VerdictSnafu { message: reason }.build());
            }
            step => {
                if let Some(word) = stage_word(&step) {
                    emit(out, styles.note_line(word).as_bytes())?;
                }
            }
        }
    }
}

/// The stage's word — the wire's hyphenated vocabulary, verbatim.
fn stage_word(frame: &WalkProgress) -> Option<&'static str> {
    match frame {
        WalkProgress::WaitingHealthyDeps => Some("waiting-healthy-deps"),
        WalkProgress::WaitingNewDeps => Some("waiting-new-deps"),
        WalkProgress::WaitingKill => Some("waiting-kill"),
        WalkProgress::WaitingPostmortem => Some("waiting-postmortem"),
        WalkProgress::WaitingPreSpawn => Some("waiting-pre-spawn"),
        WalkProgress::WaitingSpawn => Some("waiting-spawn"),
        _ => None,
    }
}
