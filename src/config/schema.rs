//! The committed schema: the emitted JSON Schema for the config
//! vocabulary (the `schema` verb's payload and the write_schema
//! seat), moved out of the root module by the file law.

use schemars::schema_for;
use std::path::PathBuf;

use super::Config;
use super::deprecate;
use super::paths;

/// Emit the JSON Schema for `necroproc.yaml`, pretty-printed with a
/// trailing newline. The wire's config-verb family (the pending status,
/// the apply/discard receipts, the pending KIND) rides in
/// `$defs` beside the config vocabulary: the daemon's hot-reload
/// surface documented where every client reads the protocol's shapes.
pub fn schema_json() -> String {
    use crate::wire::ApplyConfigResponse;
    use crate::wire::CategoriesResponse;
    use crate::wire::CategorySummary;
    use crate::wire::ConfigDiff;
    use crate::wire::ConfigPendingKind;
    use crate::wire::DescribeResponse;
    use crate::wire::DiscardConfigResponse;
    use crate::wire::HealthFrame;
    use crate::wire::OperationEvent;
    use crate::wire::OperationKind;
    use crate::wire::OperationView;
    use crate::wire::PendingConfig;
    use crate::wire::PendingConfigResponse;
    use crate::wire::PinOutcome;
    use crate::wire::PinResponse;
    use crate::wire::PresetDescription;
    use crate::wire::ProcessDescription;
    use crate::wire::ProcessStats;
    use crate::wire::RestartResponse;
    use crate::wire::ReviveResponse;
    use crate::wire::StatsFrame;
    use crate::wire::TaskDescription;
    use crate::wire::WalkProgress;
    use crate::wire::WalkReceipt;

    let mut root = schema_for!(Config);
    {
        let object = root.ensure_object();
        let defs = object
            .entry("$defs")
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        let defs = defs
            .as_object_mut()
            .expect("the schema's $defs is an object");
        for (name, schema) in [
            (
                "PendingConfig",
                serde_json::to_value(schema_for!(PendingConfig))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "ConfigPendingKind",
                serde_json::to_value(schema_for!(ConfigPendingKind))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "PendingConfigResponse",
                serde_json::to_value(schema_for!(PendingConfigResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "HealthFrame",
                serde_json::to_value(schema_for!(HealthFrame))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "ApplyConfigResponse",
                serde_json::to_value(schema_for!(ApplyConfigResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "ConfigDiff",
                serde_json::to_value(schema_for!(ConfigDiff))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "DiscardConfigResponse",
                serde_json::to_value(schema_for!(DiscardConfigResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "PinResponse",
                serde_json::to_value(schema_for!(PinResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "WorkspacesResponse",
                serde_json::to_value(schema_for!(crate::wire::WorkspacesResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "WorkspaceSummary",
                serde_json::to_value(schema_for!(crate::wire::WorkspaceSummary))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "CategoriesResponse",
                serde_json::to_value(schema_for!(CategoriesResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "CategorySummary",
                serde_json::to_value(schema_for!(CategorySummary))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "DescribeResponse",
                serde_json::to_value(schema_for!(DescribeResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "TaskDescription",
                serde_json::to_value(schema_for!(TaskDescription))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "ProcessDescription",
                serde_json::to_value(schema_for!(ProcessDescription))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "PresetDescription",
                serde_json::to_value(schema_for!(PresetDescription))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "PinOutcome",
                serde_json::to_value(schema_for!(PinOutcome))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "RestartResponse",
                serde_json::to_value(schema_for!(RestartResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "ReviveResponse",
                serde_json::to_value(schema_for!(ReviveResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "WalkReceipt",
                serde_json::to_value(schema_for!(WalkReceipt))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "WalkProgress",
                serde_json::to_value(schema_for!(WalkProgress))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "OperationKind",
                serde_json::to_value(schema_for!(OperationKind))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "OperationView",
                serde_json::to_value(schema_for!(OperationView))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "OperationEvent",
                serde_json::to_value(schema_for!(OperationEvent))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "StatsFrame",
                serde_json::to_value(schema_for!(StatsFrame))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "ProcessStats",
                serde_json::to_value(schema_for!(ProcessStats))
                    .expect("schema serialization cannot fail"),
            ),
        ] {
            // Each def sheds its own dialect key — the root declares it.
            let mut value = schema;
            if let Some(object) = value.as_object_mut() {
                object.remove("$schema");
            }
            // THE RE-ANCHOR: schemars emitted each DTO as its OWN
            // document — every `#/...` ref inside it was root-relative
            // FOR THAT ROOT. After the splice the refs must point
            // through the HOST document: `#/$defs/ProcessName` under
            // `ConfigDiff` is `#/$defs/ConfigDiff/$defs/ProcessName`.
            // Without this pass the spliced refs dangle — every YAML
            // LSP refuses them (`cannot resolve $ref`).
            anchor_refs(&mut value, name);
            defs.insert(name.to_string(), value);
        }

        // THE DEPRECATED ALIASES, DOCUMENTED: the old keys still read
        // (translated to their new spellings), so the schema must
        // still list them — deprecated-in-favor, the descriptions
        // pointing at the new keys — or every editor flags an honest
        // old key as unknown. `stdout_as_env_bequest` is HookScript's
        // own; `env_file` is the alias on all five structs that carry
        // `env_files` — one loop, the precedent generalized (122 put
        // the list on `[server]` too). Unlike `env_file`, the list
        // aliases take exactly the same values as their replacements.
        if let Some(hook) = defs
            .get_mut("HookScript")
            .and_then(|hook| hook.as_object_mut())
            && let Some(props) = hook
                .get_mut("properties")
                .and_then(|props| props.as_object_mut())
        {
            props.insert(
                String::from("stdout_as_env_bequest"),
                serde_json::json!({
                    "deprecated": true,
                    "description": "Deprecated alias: reads exactly as `stdout_piped_to: env_bequest` (false as `screen`). Write the new key — the old key beside it refuses the config.",
                }),
            );
        }
        for name in [
            "Process",
            "Preset",
            "HookScript",
            "LifecycleHook",
            "Server",
            "Task",
        ] {
            if let Some(def) = defs.get_mut(name).and_then(|def| def.as_object_mut())
                && let Some(props) = def
                    .get_mut("properties")
                    .and_then(|props| props.as_object_mut())
            {
                props.insert(
                    String::from("env_file"),
                    serde_json::json!({
                        "deprecated": true,
                        "description": "Deprecated alias: reads exactly as `env_files` with the path as its one item (a REQUIRED entry). Write the new key — the old key beside it refuses the config.",
                    }),
                );
                for (alias, canonical) in [("watchs", "watches"), ("env_filters", "env_whitelist")]
                {
                    let Some(mut list) = props.get(canonical).cloned() else {
                        continue;
                    };
                    list["deprecated"] = true.into();
                    list["description"] = format!(
                        "Deprecated alias for `{canonical}`. Use `{canonical}` instead. Both spellings in one mapping cause a duplicate field error."
                    ).into();
                    props.insert(alias.into(), list);
                }
            }
        }
        // THE TOMBSTONE (127.2): `scrollback` — a line count the engine
        // cannot promise — still parses on `[server]` and sets nothing.
        // The schema marks it deprecated with the registry row's own
        // words (`deprecate::row`), so an editor flags an honest old
        // key as deprecated, never as unknown, and the two surfaces
        // cannot drift.
        if let Some(def) = defs.get_mut("Server").and_then(|def| def.as_object_mut())
            && let Some(props) = def
                .get_mut("properties")
                .and_then(|props| props.as_object_mut())
        {
            props.insert(
                String::from("scrollback"),
                serde_json::json!({
                    "deprecated": true,
                    "description": deprecate::row("scrollback")
                        .expect("the scrollback tombstone carries its registry row"),
                }),
            );
        }
    }
    let mut json =
        serde_json::to_string_pretty(&root).expect("JSON Schema serialization cannot fail");
    json.push('\n');
    json
}

/// Rewrite every in-document ref of a spliced def to point through the
/// host document: fragment `#/a/b` under host `Name` becomes
/// `#/$defs/Name/a/b` (the spliced root now lives at the host's
/// `$defs.Name`). Plain fragments (`#`) anchor at the def itself.
fn anchor_refs(value: &mut serde_json::Value, host: &str) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if key == "$ref" {
                    if let Some(fragment) = child.as_str() {
                        if let Some(rest) = fragment.strip_prefix("#/") {
                            *child = serde_json::Value::String(format!("#/$defs/{host}/{rest}"));
                        } else if fragment == "#" {
                            *child = serde_json::Value::String(format!("#/$defs/{host}"));
                        }
                    }
                } else {
                    anchor_refs(child, host);
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                anchor_refs(item, host);
            }
        }
        _ => {}
    }
}

/// Write the schema into the config dir, creating it if needed;
/// returns the written path.
pub fn write_schema() -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(paths::config_dir())?;
    let path = paths::schema_path();
    std::fs::write(&path, schema_json())?;
    Ok(path)
}
