use super::*;
use crate::error::client::RequestSnafu;
use crate::wire::AbortTaskResponse;
use crate::wire::ResizeSeatGrant;
use crate::wire::encoded;
use bytes::Buf;
use bytes::Bytes;
use bytes::BytesMut;
use std::io::IsTerminal;
use std::io::Read;
use std::process::ExitCode;
use tokio::signal::unix::SignalKind;
use tokio::signal::unix::signal;

fn task_refusal(error: ClientError) -> Error {
    match error {
        ClientError::Api {
            status: 404,
            message,
            ..
        } if message.is_empty() => VerdictSnafu {
            message: "the running daemon does not support tasks",
        }
        .build(),
        other => refusal(other),
    }
}

pub async fn abort(name: String, config: Option<&Path>) -> Result<(), Error> {
    let client = connect(config).await?;
    let name = workspace::one(&client, name).await?;
    warn_version_mismatch(&client, config, &format!("abort {name}"));
    // The abort reply only carries state. Resolve the identity for the
    // already-stopped receipt and address that same task on the wire.
    let target = super::request_target(&client, &name).await?;
    let reply: AbortTaskResponse = client
        .post_json(
            &format!("/tasks/{}/abort", encoded(target.operand.as_str())),
            &(),
        )
        .await
        .map_err(task_refusal)?;
    if !reply.stopped {
        emit(
            &mut stdout(),
            format!("{} is not running\n", target.name).as_bytes(),
        )?;
    }
    Ok(())
}

pub async fn inspect(name: String, config: Option<&Path>) -> Result<(), Error> {
    let client = connect(config).await?;
    let name = workspace::one(&client, name).await?;
    warn_version_mismatch(&client, config, &format!("inspect {name}"));
    let route = format!("/tasks/{}/trail", encoded(&name));
    let mut reply = client.task_stream(&route).await.map_err(task_refusal)?;
    let mut out = stdout();
    while let Some(bytes) = reply.chunk().await.context(RequestSnafu {
        route: route.clone(),
    })? {
        if let Err(e) = out.write_all(&bytes).and_then(|()| out.flush()) {
            if e.kind() == std::io::ErrorKind::BrokenPipe {
                break;
            }
            return Err(IoSnafu.into_error(e));
        }
    }
    Ok(())
}

struct Raw;
impl Drop for Raw {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

fn task_size(terminal: Option<(u16, u16)>) -> (u16, u16) {
    terminal.unwrap_or((crate::config::DEFAULT_ROWS, crate::config::DEFAULT_COLS))
}

#[test]
fn task_size_uses_the_terminal_or_the_fixed_defaults() {
    assert_eq!(task_size(None), (24, 80));
    assert_eq!(task_size(Some((33, 111))), (33, 111));
}

async fn resize(client: &Client, grant: &ResizeSeatGrant) -> Result<(), Error> {
    let (rows, cols) = task_size(crate::util::term::terminal_size());
    let request = ResizeRequest {
        process: grant.process.clone(),
        token: grant.token.clone(),
        rows,
        cols,
    };
    client
        .post_json::<_, ResizeResponse>("/resize", &request)
        .await
        .map_err(refusal)?;
    Ok(())
}

fn stdin_body() -> reqwest::Body {
    let (tx, rx) = tokio::sync::mpsc::channel(16);
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        let mut buf = [0; 8192];
        loop {
            let chunk = match input.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => Ok(Bytes::copy_from_slice(&buf[..n])),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => Err(e),
            };
            if tx.blocking_send(chunk).is_err() {
                break;
            }
        }
    });
    reqwest::Body::wrap_stream(tokio_stream::wrappers::ReceiverStream::new(rx))
}

// Each framed payload is one daemon output chunk, even when the HTTP
// transport splits it. Only a whole stamped banner gets plain rendering.
fn plain_banner(frame: &[u8]) -> Option<String> {
    if !frame.starts_with(b"\x1b[") || !frame.ends_with(" ───\x1b[0m\r\n".as_bytes()) {
        return None;
    }
    let text = std::str::from_utf8(frame).ok()?;
    let (prefix, line) = text.split_once("\x1b[2m─── ")?;
    // A spawn can clear the screen; a resize can overwrite its predecessor.
    if !matches!(prefix, "" | "\x1b[22J\x1b[H") {
        let row = prefix.strip_prefix("\x1b[")?.strip_suffix(";1H\x1b[2K")?;
        row.parse::<u16>().ok()?;
    }
    let (stamp, _) = line.split_once(" · [default] · ")?;
    crate::screen::tail::is_banner_stamp(stamp)
        .then(|| anstream::adapter::strip_str(text).collect())
}

#[test]
fn only_complete_stamped_task_banners_lose_terminal_controls() {
    let line = "─── 2026-12-25T08:12:00+07:00 · [default] · resized to 24×80 ───";
    for prefix in ["", "\x1b[22J\x1b[H", "\x1b[4;1H\x1b[2K"] {
        let frame = format!("{prefix}\x1b[2m{line}\x1b[0m\r\n");
        assert_eq!(
            plain_banner(frame.as_bytes()).unwrap(),
            format!("{line}\r\n")
        );
    }
    assert!(plain_banner(b"\x1b[2mchild\x1b[0m\r\n").is_none());
    assert!(plain_banner(b"\xff\x1b[31m").is_none());
    assert!(
        plain_banner("\x1b[2m─── child · [default] · done ───\x1b[0m\r\n".as_bytes()).is_none()
    );
}

pub async fn exec(
    name: String,
    values: Vec<String>,
    config: Option<&Path>,
) -> Result<ExitCode, Error> {
    let client = connect(config).await?;
    let name = workspace::one(&client, name).await?;
    warn_version_mismatch(&client, config, &format!("exec {name}"));
    let name = encoded(&name);
    let mut winch = signal(SignalKind::window_change()).context(IoSnafu)?;
    let mut terminate = signal(SignalKind::terminate()).context(IoSnafu)?;
    let mut hangup = signal(SignalKind::hangup()).context(IoSnafu)?;
    // Set the initial size before the daemon opens the PTY. Keep the
    // lease stream in scope for the entire run, even without a terminal.
    let route = format!("/sse/resize-seat?process={name}&task=true");
    let mut lease = client.sse(&route).await.map_err(task_refusal)?;
    let event = lease
        .next()
        .await
        .ok_or_else(|| StreamEndedSnafu { route }.build())??;
    let grant: ResizeSeatGrant = serde_json::from_str(&event.data).map_err(|_| {
        VerdictSnafu {
            message: "invalid resize grant",
        }
        .build()
    })?;
    resize(&client, &grant).await?;

    let mut route = format!("/tasks/{name}/exec?framed=true");
    for value in values {
        route.push_str("&arg=");
        route.push_str(&encoded(&value));
    }
    let mut reply = client.task_stream(&route).await.map_err(task_refusal)?;
    // A task whose last startup hook pipes its stdin takes nothing from
    // this terminal: no raw mode and no forwarded bytes — its Ctrl-C
    // stays the terminal's own and ends this client like any hang-up.
    let piped = reply
        .headers()
        .get("x-task-stdin")
        .and_then(|v| v.to_str().ok())
        == Some("hook");
    let token = reply
        .headers()
        .get("x-task-input")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| {
            VerdictSnafu {
                message: "missing task input grant",
            }
            .build()
        })?
        .to_owned();
    let _raw = if !piped && std::io::stdin().is_terminal() {
        crossterm::terminal::enable_raw_mode().context(IoSnafu)?;
        Some(Raw)
    } else {
        None
    };
    let input_route = format!("/tasks/{name}/input");
    let mut input = std::pin::pin!(async {
        if piped {
            return;
        }
        // A short task may exit before the input POST reaches it.
        if let Err(err) = client.task_input(&input_route, &token, stdin_body()).await {
            tracing::debug!("task input ended: {err}");
        }
    });
    let mut sending = true;
    let mut out = stdout();
    let terminal = out.is_terminal();
    let mut buffer = BytesMut::new();
    loop {
        tokio::select! {
            _ = terminate.recv() => return Ok(ExitCode::FAILURE),
            _ = hangup.recv() => return Ok(ExitCode::FAILURE),
            _ = winch.recv() => resize(&client, &grant).await?,
            _ = &mut input, if sending => sending = false,
            data = reply.chunk() => {
                let bytes = data.context(RequestSnafu { route: route.clone() })?
                    .ok_or_else(|| StreamEndedSnafu { route: route.clone() }.build())?;
                buffer.extend_from_slice(&bytes);
                while buffer.len() >= 4 {
                    let len = (&buffer[..4]).get_u32() as usize;
                    if buffer.len() < 4 + len.max(1) { break; }
                    if len == 0 { return Ok(ExitCode::from(buffer[4])); }
                    buffer.advance(4);
                    let frame = buffer.split_to(len);
                    let plain = if terminal { None } else { plain_banner(&frame) };
                    let bytes = plain.as_ref().map_or(&frame[..], |line| line.as_bytes());
                    out.write_all(bytes).and_then(|()| out.flush()).context(IoSnafu)?;
                }
            }
        }
    }
}
