use super::*;

#[test]
fn seals_belong_to_the_process_and_reach_every_instruction_as_written() {
    let yaml = r#"
processes:
  - name: one
    cmd: app
    seals: [./script, "$ROOT/config"]
  - name: many
    seals: [./script, "$ROOT/config"]
    presets:
      - {name: a, cmd: app, cwd: a}
      - {name: b, cmd: app, cwd: b}
"#;
    let config = normalize_of(yaml_serde::from_str(yaml).unwrap()).unwrap();
    let bodies: Vec<_> = config
        .processes
        .values()
        .flat_map(|p| p.presets.values())
        .collect();
    assert_eq!(bodies.len(), 3);
    for body in bodies {
        assert_eq!(
            body.seals,
            [PathBuf::from("./script"), PathBuf::from("$ROOT/config")]
        );
        assert!(body.watches.process.is_empty());
        assert!(body.watches.preset.is_empty());
    }
}

#[test]
fn a_preset_cannot_override_seals() {
    let err = yaml_serde::from_str::<Config>(
        "processes: [{name: app, presets: [{name: dev, cmd: x, seals: []}]}]",
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("unknown field") && err.contains("seals"),
        "{err}"
    );
}
