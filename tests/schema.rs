//! The committed schema copy (a `.schema.json` in-repo for YAML
//! LSP mapping) must never drift from the DTOs — this test regenerates the
//! schema in memory and compares byte-for-byte — and every `$ref` in it
//! must RESOLVE: the wire defs are spliced under the root's `$defs`, so
//! each splice re-anchors its refs through the host document (a
//! `cannot resolve $ref` from a YAML LSP means a splice forgot the
//! anchor).

use necroproc::config;
use serde_json::Value;

/// The repo copy, read at compile time.
const COMMITTED: &str = include_str!("../necroproc.schema.json");

#[test]
fn workspace_is_optional_closed_and_requires_only_a_name() {
    let schema: Value = serde_json::from_str(COMMITTED).unwrap();
    assert_eq!(
        schema["properties"]["workspace"]["anyOf"][0]["$ref"],
        "#/$defs/Workspace"
    );
    let ws = &schema["$defs"]["Workspace"];
    assert_eq!(ws["additionalProperties"], false);
    assert_eq!(ws["required"], serde_json::json!(["name"]));
    assert!(ws["properties"]["cwd"].is_object());
    let description = &schema["$defs"]["DescribeResponse"]["properties"];
    assert!(description["root_workspace"].is_object());
    assert_eq!(description["workspace_required"]["default"], false);
    assert_eq!(
        schema["$defs"]["WorkspaceSummary"]["required"],
        serde_json::json!(["name", "cwd"])
    );
    assert_eq!(
        schema["$defs"]["WorkspacesResponse"]["properties"]["workspaces"]["type"],
        "array"
    );
}

#[test]
fn tasks_have_a_closed_flat_schema() {
    let schema: Value = serde_json::from_str(COMMITTED).unwrap();
    assert_eq!(
        schema["properties"]["tasks"]["items"]["$ref"],
        "#/$defs/Task"
    );
    let task = &schema["$defs"]["Task"];
    assert_eq!(task["additionalProperties"], false);
    assert_eq!(
        task["properties"]["before_init"]["items"]["$ref"],
        "#/$defs/HookScript"
    );
    assert_eq!(
        task["properties"]["post_cleanup"]["items"]["$ref"],
        "#/$defs/LifecycleHook"
    );
    assert_eq!(task["properties"]["seals"]["items"]["type"], "string");
    assert_eq!(task["properties"]["depends_on"]["items"]["type"], "string");
    assert_eq!(
        task["properties"]["parameters"]["items"]["$ref"],
        "#/$defs/TaskParameter"
    );
    let parameter = &schema["$defs"]["TaskParameter"];
    assert_eq!(parameter["additionalProperties"], false);
    assert_eq!(parameter["required"], serde_json::json!(["name"]));
    assert_eq!(
        schema["$defs"]["ParameterSpec"]["enum"],
        serde_json::json!(["required", "optional", "wildcard"])
    );
    for field in [
        "before_init",
        "post_cleanup",
        "env_file",
        "secrets",
        "categories",
    ] {
        assert!(task["properties"].get(field).is_some(), "{field}");
    }
    for field in ["presets", "check", "watches", "on_restart"] {
        assert!(task["properties"].get(field).is_none(), "{field}");
    }
}

#[test]
fn seals_are_process_only() {
    let schema: Value = serde_json::from_str(COMMITTED).unwrap();
    let defs = &schema["$defs"];
    assert_eq!(
        defs["Process"]["properties"]["seals"]["items"]["type"],
        "string"
    );
    assert!(defs["Preset"]["properties"].get("seals").is_none());
}

#[test]
fn committed_schema_matches_the_dtos() {
    let generated = config::schema_json();
    assert!(
        COMMITTED == generated,
        "necroproc.schema.json is stale — refresh the repo copy:\n  cargo run -- schema\n  cp {} necroproc.schema.json",
        necroproc::util::paths::schema_path().display(),
    );
}

#[test]
fn secret_namespace_is_optional() {
    let schema: Value = serde_json::from_str(COMMITTED).unwrap();
    let reference = &schema["$defs"]["SecretRef"];
    assert_eq!(reference["properties"]["namespace"]["default"], "default");
    assert!(
        !reference["required"]
            .as_array()
            .unwrap()
            .iter()
            .any(|field| field == "namespace")
    );
}

#[test]
fn legacy_lists_match_their_canonical_schemas() {
    let schema: Value = serde_json::from_str(COMMITTED).unwrap();
    let defs = schema["$defs"].as_object().unwrap();
    for (alias, canonical, owners) in [
        ("watchs", "watches", &["Preset", "Process"][..]),
        (
            "env_filters",
            "env_whitelist",
            &["HookScript", "LifecycleHook", "Preset", "Process", "Task"][..],
        ),
    ] {
        let mut found: Vec<_> = defs
            .iter()
            .filter(|(_, def)| def["properties"].get(alias).is_some())
            .map(|(name, _)| name.as_str())
            .collect();
        found.sort_unstable();
        assert_eq!(found, owners, "{alias}");
        for &name in owners {
            let props = &defs[name]["properties"];
            let current = &props[canonical];
            assert_eq!(current["type"], "array");
            assert_eq!(current["items"]["type"], "string");
            assert!(current.get("deprecated").is_none());
            let legacy = &props[alias];
            assert_eq!(legacy["deprecated"], true);
            let text = legacy["description"].as_str().unwrap();
            assert!(text.contains(canonical) && text.contains("duplicate field"));
            let mut expected = current.clone();
            expected["deprecated"] = true.into();
            expected["description"] = legacy["description"].clone();
            assert_eq!(legacy, &expected, "{name}.{alias}");
        }
    }
}

/// EVERY `$ref` resolves: walk the whole document, follow each
/// in-document fragment (`#/a/b` — JSON-pointer semantics, `~0`/`~1`
/// escapes honored), and refuse any that dangles. This is the LSP's
/// complaint as a test: a schema a YAML language server cannot
/// resolve is a schema that does not document anything.
#[test]
fn every_schema_ref_resolves() {
    let schema: Value = serde_json::from_str(COMMITTED).expect("the committed schema parses");
    let mut refs = Vec::new();
    collect_refs(&schema, "$", &mut refs);
    assert!(
        !refs.is_empty(),
        "the schema carries refs — the walk must see them"
    );
    for (at, reference) in refs {
        let Some(fragment) = reference.strip_prefix("#/") else {
            panic!("a non-fragment ref at {at}: {reference} — the schema is self-contained");
        };
        let mut node = &schema;
        for part in fragment.split('/') {
            let part = part.replace("~1", "/").replace("~0", "~");
            node = node
                .get(&part)
                .unwrap_or_else(|| panic!("the ref at {at} dangles: {reference}"));
        }
    }
}

/// Every `$ref` in the document, with its JSON path (for the failure
/// message only).
fn collect_refs(node: &Value, at: &str, refs: &mut Vec<(String, String)>) {
    match node {
        Value::Object(map) => {
            for (key, child) in map {
                if key == "$ref" {
                    if let Some(reference) = child.as_str() {
                        refs.push((at.to_string(), reference.to_string()));
                    }
                } else {
                    collect_refs(child, &format!("{at}/{key}"), refs);
                }
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                collect_refs(item, &format!("{at}/{index}"), refs);
            }
        }
        _ => {}
    }
}
