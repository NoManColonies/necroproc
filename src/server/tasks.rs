use super::ApiState;
use super::Failure;
use super::Shared;
use super::approval::Scope;
use crate::config::task::Parameter;
use crate::entity::OutputChunk;
use crate::entity::ProcessName;
use crate::entity::State as Phase;
use crate::supervisor::grimoire::tasks::Run;
use crate::wire::AbortTaskResponse;
use crate::wire::ApiError;
use crate::wire::ParameterDescription;
use crate::wire::TaskDescription;
use axum::Json;
use axum::body::Body;
use axum::extract::Path;
use axum::extract::Query;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::response::Response;
use bytes::Bytes;
use std::io::Read;
use std::sync::Arc;
use tokio::sync::broadcast;
use tokio::sync::mpsc;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::ReceiverStream;

/// Static task definitions for `/describe`, in declaration order.
pub(super) fn descriptions(config: &crate::config::ResolvedConfig) -> Vec<TaskDescription> {
    config
        .task_order
        .iter()
        .map(|name| {
            let task = &config.tasks[name];
            TaskDescription {
                name: name.clone(),
                command: super::lifecycle::command_line(&task.cmd, &task.args),
                parameters: config.task_parameters[name]
                    .iter()
                    .map(describe_parameter)
                    .collect(),
                depends_on: task.depends_on.clone(),
                categories: config.task_categories[name].clone(),
                secrets: task
                    .secrets
                    .iter()
                    .map(|reference| reference.key().to_string())
                    .collect(),
            }
        })
        .collect()
}

fn describe_parameter(parameter: &Parameter) -> ParameterDescription {
    match parameter {
        Parameter::Required(name) => ParameterDescription::Required { name: name.clone() },
        Parameter::Defaulted(name, value) => ParameterDescription::Optional {
            name: name.clone(),
            default: Some(value.clone()),
        },
        Parameter::Optional(name) => ParameterDescription::Optional {
            name: name.clone(),
            default: None,
        },
        Parameter::Wildcard(name) => ParameterDescription::Wildcard { name: name.clone() },
    }
}

pub(super) async fn list(State(g): State<Shared>) -> Json<crate::wire::TasksSnapshot> {
    Json(g.tasks.snapshot())
}

pub(super) async fn refresh(State(g): State<Shared>) -> Result<StatusCode, Failure> {
    if !g.tasks.refresh(&g.events) {
        return Err(conflict("no finished tasks to refresh".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(super) fn lookup(g: &Shared, name: &ProcessName) -> Result<Option<Arc<Run>>, Failure> {
    g.tasks.get(name).ok_or_else(|| {
        if g.metadata(name).is_some() {
            conflict(format!("{name} is a process"))
        } else {
            Failure(
                ApiError::new(format!("no such task: {name}")),
                StatusCode::NOT_FOUND,
            )
        }
    })
}

fn conflict(message: String) -> Failure {
    Failure(ApiError::new(message), StatusCode::CONFLICT)
}

#[derive(serde::Deserialize)]
pub(super) struct Options {
    #[serde(default)]
    framed: bool,
}

pub(super) fn fill(parameters: &[Parameter], values: Vec<String>) -> Result<Vec<String>, String> {
    let count = values.len();
    let mut values = values.into_iter();
    let mut args = Vec::new();
    for parameter in parameters {
        match parameter {
            Parameter::Required(name) => args.push(
                values
                    .next()
                    .ok_or_else(|| format!("missing required parameter `{name}`"))?,
            ),
            Parameter::Defaulted(_, default) => {
                args.push(values.next().unwrap_or_else(|| default.clone()));
            }
            Parameter::Optional(_) => args.extend(values.next()),
            Parameter::Wildcard(_) => args.extend(values.by_ref()),
        }
    }
    if values.len() != 0 {
        return Err(format!(
            "too many arguments: expected at most {}, got {count}",
            parameters.len()
        ));
    }
    Ok(args)
}

pub(super) async fn exec(
    State(api): State<ApiState>,
    Path(name): Path<ProcessName>,
    Query(options): Query<Options>,
    // A sequence of pairs preserves repeated arg keys, including empty values.
    Query(query): Query<Vec<(String, String)>>,
) -> Result<Response, Failure> {
    let config = api.config.current();
    let name = super::resolve(&config, name.as_str())?;
    let busy = || conflict(format!("{name} is already running"));
    if lookup(&api.grimoire, &name)?.is_some_and(|r| r.running()) {
        return Err(busy());
    }
    let body = config.tasks.get(&name).ok_or_else(super::approval::stale)?;
    let values = query
        .into_iter()
        .filter_map(|(key, value)| (key == "arg").then_some(value))
        .collect();
    let args = fill(&config.task_parameters[&name], values)
        .map_err(|reason| conflict(format!("task `{name}`: {reason}")))?;
    let scope = Scope::Exec(body);
    api.starts(scope, &[], false, false)?;
    let plan = api
        .approve(
            config.clone(),
            "Execute task",
            std::slice::from_ref(&name),
            scope,
        )
        .await?;
    let commit = api.commit_selection(&plan)?;
    let reservation = api.starts(scope, &[], false, true)?;
    let plan = crate::supervisor::forest::plan_task(&api.grimoire.metadata.read(), body)?;
    let start = crate::supervisor::grimoire::tasks::Start {
        plan,
        commit,
        reservation,
    };
    let mut key = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut key))
        .map_err(|_| conflict("cannot create task input token".into()))?;
    let token = format!("{:032x}", u128::from_ne_bytes(key));
    let mut instruction = body.clone();
    // The launcher expands args once. Quote every dollar in parameters
    // (including defaults) so the child receives their exact text.
    instruction
        .args
        .extend(args.into_iter().map(|arg| arg.replace('$', "$$")));
    let (run, rx) = api
        .grimoire
        .claim_task(instruction, token.clone(), start)
        .ok_or_else(busy)?;
    let stream = output(run, rx, None, true, options.framed);
    // `hook`: the last startup hook pipes this task's stdin to EOF, and
    // the executor's bytes never reach it.
    let stdin = if body.pipes_stdin() {
        "hook"
    } else {
        "executor"
    };
    Ok((
        [
            ("content-type", "application/octet-stream"),
            ("x-task-input", &token),
            ("x-task-stdin", stdin),
        ],
        stream,
    )
        .into_response())
}

pub(super) async fn trail(
    State(config): State<super::ConfigShared>,
    State(g): State<Shared>,
    Path(name): Path<ProcessName>,
) -> Result<Response, Failure> {
    let name = super::resolve(&config.current(), name.as_str())?;
    let Some(run) = lookup(&g, &name)? else {
        return Ok(format!("{name} has never run\n").into_response());
    };
    let (rx, snapshot) = super::sse::subscribe_and_snapshot(&run.meta).await;
    Ok(output(run, rx, Some(snapshot), false, false).into_response())
}

struct Owner(Option<Arc<Run>>);
impl Drop for Owner {
    fn drop(&mut self) {
        if let Some(run) = &self.0
            && run.running()
        {
            run.abort();
        }
    }
}

async fn landed(exit: &mut tokio::sync::watch::Receiver<Option<u8>>) {
    let _ = exit.wait_for(Option::is_some).await;
}

fn output(
    run: Arc<Run>,
    mut rx: broadcast::Receiver<OutputChunk>,
    snapshot: Option<String>,
    owner: bool,
    framed: bool,
) -> Body {
    let guard = Owner(owner.then(|| run.clone()));
    let (tx, chunks) = mpsc::channel::<Result<Bytes, std::io::Error>>(16);
    tokio::spawn(async move {
        if let Some(text) = snapshot
            && tx.send(Ok(text.into())).await.is_err()
        {
            return;
        }
        let mut exit = run.exit.subscribe();
        loop {
            tokio::select! {
                biased;
                _ = tx.closed() => return,
                item = rx.recv() => {
                    let Ok(chunk) = item else {
                        let _ = tx.send(Err(std::io::Error::other("task output lagged"))).await;
                        return;
                    };
                    let bytes = chunk.as_slice();
                    if bytes.is_empty() { continue; }
                    let data = if framed {
                        [&(bytes.len() as u32).to_be_bytes()[..], bytes].concat().into()
                    } else { Bytes::copy_from_slice(bytes) };
                    if tx.send(Ok(data)).await.is_err() { return; }
                }
                _ = landed(&mut exit) => {
                    // The terminal barrier precedes the exit notification.
                    // A final chunk can have arrived between the two polls.
                    if !rx.is_empty() { continue; }
                    if framed {
                        let code = exit.borrow().unwrap_or(1);
                        let _ = tx.send(Ok(Bytes::from(vec![0,0,0,0,code]))).await;
                    }
                    return;
                }
            }
        }
    });
    Body::from_stream(ReceiverStream::new(chunks).map(move |item| {
        let _keep_alive = &guard;
        item
    }))
}

pub(super) async fn abort(
    State(config): State<super::ConfigShared>,
    State(g): State<Shared>,
    Path(name): Path<ProcessName>,
) -> Result<Json<AbortTaskResponse>, Failure> {
    let name = super::resolve(&config.current(), name.as_str())?;
    let run = lookup(&g, &name)?;
    let stopped = run.as_ref().is_some_and(|r| r.running());
    if let Some(run) = &run
        && stopped
    {
        run.abort();
        let _ = run.exit.subscribe().wait_for(Option::is_some).await;
    }
    let state = run.map_or(Phase::Idle, |r| r.meta.state.borrow().clone());
    Ok(Json(AbortTaskResponse { state, stopped }))
}

pub(super) async fn input(
    State(config): State<super::ConfigShared>,
    State(g): State<Shared>,
    Path(name): Path<ProcessName>,
    headers: HeaderMap,
    body: Body,
) -> Result<StatusCode, Failure> {
    let name = super::resolve(&config.current(), name.as_str())?;
    let run = lookup(&g, &name)?
        .filter(|r| r.running())
        .ok_or_else(|| conflict(format!("{name} is not running")))?;
    if headers.get("x-task-input").and_then(|v| v.to_str().ok()) != Some(&run.token) {
        return Err(conflict("only the executing client can send input".into()));
    }
    if run.piped_stdin {
        return Err(conflict(
            "the task's stdin is piped from its last before_init hook".into(),
        ));
    }
    let tx = run
        .input
        .lock()
        .take()
        .ok_or_else(|| conflict("task input already claimed".into()))?;
    let mut stream = body.into_data_stream();
    let mut exit = run.exit.subscribe();
    loop {
        tokio::select! {
            _ = landed(&mut exit) => break,
            chunk = stream.next() => match chunk {
                Some(Ok(bytes)) => if tx.send(bytes).await.is_err() { break; },
                Some(Err(_)) => break,
                None => {
                    // PTYs have no half-close. Flush an unterminated line,
                    // then deliver EOF at the start of the next line.
                    let _ = tx.send(Bytes::from_static(b"\x04\x04")).await;
                    break;
                }
            }
        }
    }
    Ok(StatusCode::NO_CONTENT)
}
