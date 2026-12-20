//! The setting page's dispatch: the mode flip's direct write and the
//! mode pick's live move with its ink stamp — the arm's law through
//! the real dispatch.

use super::*;

/// THE FLIP ARM'S WRITE: the `0` on the setting page (and everywhere
/// else) flips the mode live AND writes the file — the leaf the
/// boot's next word.
#[test]
fn the_zero_flip_persists_the_leaf() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    let dir = std::env::temp_dir().join(format!("necroproc-keys-flip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the scratch dir");
    let path = dir.join("necroproc-setting.toml");
    state.setting = crate::tui::setting::SettingPage::new(path.clone(), None);

    // The bare world boots dark: the flip lands light — the session
    // live, the file born whole.
    assert_eq!(state.theme_mode, crate::tui::theme::ModeState::Dark);
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('0')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Continue
    ));
    assert_eq!(
        state.theme_mode,
        crate::tui::theme::ModeState::Light,
        "the flip moved live"
    );
    let text = std::fs::read_to_string(&path).expect("the flip wrote the file");
    assert!(
        text.contains("default = \"light\""),
        "the flip's leaf landed: {text:?}"
    );

    // The flip back: the file restated, the leaf following.
    handle_key(
        key(KeyCode::Char('0')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(state.theme_mode, crate::tui::theme::ModeState::Dark);
    let text = std::fs::read_to_string(&path).expect("the restated file");
    assert!(
        text.contains("default = \"dark\""),
        "the flip's leaf followed: {text:?}"
    );
    std::fs::remove_file(&path).ok();
}

/// THE PICK ARM'S STAMP: the space on the mode row opens its pane —
/// the focus right, the options walked — and the space on the option
/// lands the live move AND stamps the draft's leaf — the save, when
/// it comes, carries the choice into the file.
#[test]
fn the_radio_arm_stamps_the_leaf() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Setting;

    // The walk to the mode row (the fifth row) and the pane's open —
    // seated on the boot's dark, the focus right.
    for _ in 0..4 {
        assert!(matches!(
            handle_key(
                key(KeyCode::Down),
                &mut state,
                &mut monitor,
                &mut monitor_driver,
                &mut dashboard_driver,
            ),
            Flow::Continue
        ));
    }
    assert!(matches!(
        handle_key(
            key(KeyCode::Char(' ')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Continue
    ));
    assert!(
        state.theme_mode == crate::tui::theme::ModeState::Dark,
        "the open never moves"
    );

    // The walk to system and the pick: the live move lands through
    // the session's doors, the leaf stamped behind it.
    assert!(matches!(
        handle_key(
            key(KeyCode::Down),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Continue
    ));
    assert!(matches!(
        handle_key(
            key(KeyCode::Char(' ')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Continue
    ));

    assert!(
        matches!(state.theme_mode, crate::tui::theme::ModeState::System(_)),
        "the pick moved the session live"
    );
    assert_eq!(
        state.setting.default_leaf(),
        Some(crate::config::DefaultMode::System),
        "the pick's leaf stamped — the save carries it"
    );
}
