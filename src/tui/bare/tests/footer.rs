//! The bare footer's tests, without a terminal: the exact wrapped
//! line, the budget's yield (tail legs whole), and the targets
//! sitting on the cells the footer paints.

use super::*;

/// THE EXACT LINE: THE RULES' OWN GRAMMAR — `─══ ` behind the legs,
/// the air, the `═` bars eating the row's surplus to the far cap,
/// all the chrome dim; the legs the hint template's (key white,
/// action dim, separators dim), the slash speaking the arrow group
/// as 22's law has it. THE GATE: `R revive` joins only where corpses
/// exist — a quiet world speaks the walk and the diary alone.
#[test]
fn the_bare_footer_speaks_the_wrapped_line() {
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(HintSurface::BareFooter, None, false, &mut hits);
    let line = bare_footer(
        &tree_legs(1),
        Rect {
            x: 0,
            y: 9,
            width: 60,
            height: 1,
        },
        None,
        &mut sink,
    );
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(
        text,
        format!(
            "─══ q quit · ↑/↓ scroll · R revive · D debug {}─",
            "═".repeat(14)
        ),
        "the bars run the row's surplus to the far cap"
    );
    assert_eq!(
        line.spans.len(),
        17,
        "cap, pair, air, four legs, air, fill, cap"
    );
    // THE CHROME: dim — the separator's own recess, cap to cap.
    for span in [
        line.spans[0].clone(),
        line.spans[1].clone(),
        line.spans[2].clone(),
        line.spans[5].clone(),
        line.spans[8].clone(),
        line.spans[11].clone(),
        line.spans[14].clone(),
        line.spans[15].clone(),
        line.spans[16].clone(),
    ] {
        assert!(
            span.style.fg.is_none() && span.style.add_modifier.contains(Modifier::DIM),
            "the chrome recedes dim: {span:?}"
        );
    }
    // THE LEGS: key white, action dim.
    assert_eq!(line.spans[3].content, "q");
    assert_eq!(line.spans[3].style.fg, Some(crate::tui::theme::key()));
    assert_eq!(line.spans[4].content, " quit");
    assert!(line.spans[4].style.add_modifier.contains(Modifier::DIM));
    assert_eq!(line.spans[6].content, "↑/↓");
    assert_eq!(line.spans[6].style.fg, Some(crate::tui::theme::key()));
    assert_eq!(line.spans[7].content, " scroll");
    assert!(line.spans[7].style.add_modifier.contains(Modifier::DIM));
    assert_eq!(line.spans[9].content, "R");
    assert_eq!(line.spans[9].style.fg, Some(crate::tui::theme::key()));
    assert_eq!(line.spans[10].content, " revive");
    assert!(line.spans[10].style.add_modifier.contains(Modifier::DIM));
    assert_eq!(line.spans[12].content, "D");
    assert_eq!(line.spans[12].style.fg, Some(crate::tui::theme::key()));
    assert_eq!(line.spans[13].content, " debug");
    assert!(line.spans[13].style.add_modifier.contains(Modifier::DIM));

    // THE GATE: a quiet world (no corpses) speaks the walk and the
    // diary alone — the batch rite's leg retires whole.
    assert_eq!(
        tree_legs(0),
        vec![("q", "quit"), ("↑/↓", "scroll"), ("D", "debug")],
        "no corpses, no revive leg"
    );
}

/// THE BUDGET: the legs yield whole from the tail while the wrapper
/// holds the row — the group leg goes first, the quit leg at the
/// very end; a yielded leg records nothing (an invisible hint is no
/// target). The fill follows the legs: whatever the yield frees, the
/// bars eat, the cap hugging the last cell either way.
#[test]
fn the_budget_yields_legs_and_the_wrapper_holds() {
    // At 20 the pair cannot fit (27 cells); the group yields, the
    // quit leg and the wrapper hold — the freed cells to the bars.
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(HintSurface::BareFooter, None, false, &mut hits);
    let line = bare_footer(
        &tree_legs(0),
        Rect {
            x: 0,
            y: 0,
            width: 20,
            height: 1,
        },
        None,
        &mut sink,
    );
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(text, format!("─══ q quit {}─", "═".repeat(8)));
    assert_eq!(hits.len(), 1, "only the kept leg is a target");
    assert_eq!(hits[0].1.key, KeyCode::Char('q'));

    // At 13 the quit leg yields too — the wrapper alone holds the row.
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(HintSurface::BareFooter, None, false, &mut hits);
    let line = bare_footer(
        &tree_legs(0),
        Rect {
            x: 0,
            y: 0,
            width: 13,
            height: 1,
        },
        None,
        &mut sink,
    );
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(
        text,
        format!("─══  {}─", "═".repeat(7)),
        "the wrapper alone, holding the whole row"
    );
    assert!(hits.is_empty(), "nothing visible, nothing clickable");
}

/// THE TARGETS SIT ON THE CELLS THE FOOTER PAINTS: the recorded rects
/// read back through the same buffer the draw painted — the whole-leg
/// target opens on `q`'s own letter, the group splits around the
/// slash (the `/` carrying no target), the wrapper's four leading
/// cells are chrome. An origin off by a cell is a click on nothing.
#[test]
fn the_bare_targets_sit_on_the_cells_the_footer_paints() {
    let mut monitor = Monitor::fixture(
        vec![
            summary("api", State::Idle),
            summary("web", State::Crashed(CrashReason::Exited(Some(1)))),
        ],
        None,
    );
    let mut dashboard = DashboardDriver::new(
        Box::pin(tokio_stream::pending()),
        &monitor.summaries,
        0,
        Vec::new(),
    );
    let seat: SeatToken = Arc::new(parking_lot::Mutex::new(None));
    let mut state = Session::new(seat, Tab::Dashboard);
    let backend = TestBackend::new(60, 10);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw_bare(
        &mut terminal,
        &mut monitor,
        &mut dashboard,
        &mut state,
        BareKind::Tree,
    )
    .expect("the draw");

    // The footer is the frame's last row; the legs sit four cells in.
    // THE CORPSE lights the revive leg — the gate's own proof.
    let hits: Vec<(u16, u16, String)> = state
        .hint_hits
        .iter()
        .filter(|(_, hit)| hit.surface == HintSurface::BareFooter)
        .map(|(rect, hit)| {
            (
                rect.x,
                rect.width,
                match hit.key {
                    KeyCode::Up => "up".to_owned(),
                    KeyCode::Down => "down".to_owned(),
                    other => format!("{other:?}"),
                },
            )
        })
        .collect();
    assert_eq!(
        hits,
        vec![
            (4, 6, format!("{:?}", KeyCode::Char('q'))),
            (13, 1, "up".to_owned()),
            (15, 1, "down".to_owned()),
            (26, 8, format!("{:?}", KeyCode::Char('R'))),
            (37, 7, format!("{:?}", KeyCode::Char('D'))),
        ],
        "the whole quit leg, the group split around the slash, the globals whole"
    );
    // THE CELLS SPEAK: the chrome's four leading cells — the rules'
    // own `─══ ` offset — the quit leg whole under its target, the
    // glyphs under the group's, the slash between them inert, the
    // globals whole under theirs.
    let buffer = terminal.backend().buffer();
    let cell = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();
    let cap: String = (0..4).map(|offset| cell(offset, 9)).collect();
    assert_eq!(cap, "─══ ", "the chrome the legs hide behind");
    let quit: String = (0..6).map(|offset| cell(4 + offset, 9)).collect();
    assert_eq!(quit, "q quit", "the whole leg under its target");
    assert_eq!(cell(13, 9), "↑", "the up glyph under its target");
    assert_eq!(cell(14, 9), "/", "the slash joins the glyphs — no target");
    assert_eq!(cell(15, 9), "↓", "the down glyph under its target");
    let label: String = (0..7).map(|offset| cell(16 + offset, 9)).collect();
    assert_eq!(label, " scroll", "the label's cells are nobody's target");
    let revive: String = (0..8).map(|offset| cell(26 + offset, 9)).collect();
    assert_eq!(revive, "R revive", "the batch rite's leg whole");
    let logs: String = (0..7).map(|offset| cell(37 + offset, 9)).collect();
    assert_eq!(logs, "D debug", "the diary's leg whole");
    // THE FILL: the air, then the `═` bars eating the surplus to the
    // far cap — the rules' own grammar, the row held whole.
    assert_eq!(cell(44, 9), " ", "the air between the legs and the fill");
    assert_eq!(cell(45, 9), "═", "the fill begins where the legs end");
    assert_eq!(cell(58, 9), "═", "the floor's bars before the cap");
    assert_eq!(cell(59, 9), "─", "the far cap hugs the row's last cell");
}

/// THE TABULAR FOOTER NAMES THE SELECT SET: the rules' own grammar
/// over the gated legs — `q quit` always, `↑/↓ select` over a catalog
/// to walk, `enter menu` riding the cursor's existence, THE ROW'S
/// QUICK VERBS behind the nav set (`p pin` by the bit, `r restart`
/// uniform over the daemon's gate), the globals after (`R revive`
/// daemon-wide, `D debug` permanent). No cursor, the menu and row
/// legs retire; an empty catalog retires the select leg with it
/// (the keybind-table law: a hint only where the verb can work).
/// The wrapper's arithmetic the tree's pins already speak — this
/// pin speaks the legs.
#[test]
fn the_tabular_footer_names_the_select_set() {
    let alive = summary("api", State::Alive);
    let legs_over_a_cursor = tabular_legs(2, Some(&alive), 1);
    assert_eq!(
        legs_over_a_cursor,
        vec![
            ("q", "quit"),
            ("↑/↓", "select"),
            ("enter", "menu"),
            ("space", "presets"),
            ("p", "pin"),
            ("r", "restart"),
            ("R", "revive"),
            ("D", "debug"),
        ],
        "the whole set behind a live cursor and a corpse"
    );

    // THE ROW VERBS' OWN GATES: the pinned bit flips the toggle's
    // word; the at-rest and in-motion states hide the restart leg
    // (the daemon's gate would not take the call); an at-rest row
    // still speaks its pin summon.
    let mut pinned = summary("api", State::Alive);
    pinned.pinned = true;
    assert_eq!(
        tabular_legs(2, Some(&pinned), 0)[4],
        ("p", "unpin"),
        "the pinned row speaks the release"
    );
    for state in &[State::Idle, State::Banished, State::Dying] {
        let resting = summary("rest", state.clone());
        let legs = tabular_legs(2, Some(&resting), 0);
        assert_eq!(
            legs,
            vec![
                ("q", "quit"),
                ("↑/↓", "select"),
                ("enter", "menu"),
                ("space", "presets"),
                ("p", "pin"),
                ("D", "debug"),
            ],
            "{state:?} hides the restart leg"
        );
    }
    let failed = summary("held", State::DepsFailed);
    let legs = tabular_legs(2, Some(&failed), 0);
    assert_eq!(legs[5], ("r", "restart"), "the held row keeps the gate");

    assert_eq!(
        tabular_legs(2, None, 0),
        vec![("q", "quit"), ("↑/↓", "select"), ("D", "debug")],
        "no cursor, no menu or row legs; no corpse, no revive leg"
    );
    assert_eq!(
        tabular_legs(0, None, 0),
        vec![("q", "quit"), ("D", "debug")],
        "an empty catalog walks nothing"
    );

    // THE EXACT LINE at 80 with the cursor and a corpse up: the
    // budget yields the tail legs whole (`R revive`, `D debug` — the
    // kept set 68 cells) behind `─══ `, the air, the floor's own
    // bars, the far cap.
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(HintSurface::BareFooter, None, false, &mut hits);
    let line = bare_footer(
        &legs_over_a_cursor,
        Rect {
            x: 0,
            y: 9,
            width: 80,
            height: 1,
        },
        None,
        &mut sink,
    );
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(
        text,
        format!(
            "─══ q quit · ↑/↓ select · enter menu · space presets · p pin · r restart {}─",
            "═".repeat(6)
        ),
        "the select set, the row verbs, and the globals behind the rules' own chrome"
    );
    // THE TARGETS: every kept leg a click target — the arrow group
    // splitting around the slash (the `/` carrying none), the row
    // verbs and the globals whole.
    let keys: Vec<String> = hits
        .iter()
        .map(|(_, hit)| match hit.key {
            KeyCode::Up => "up".to_owned(),
            KeyCode::Down => "down".to_owned(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        keys,
        vec![
            format!("{:?}", KeyCode::Char('q')),
            "up".to_owned(),
            "down".to_owned(),
            format!("{:?}", KeyCode::Enter),
            format!("{:?}", KeyCode::Char(' ')),
            format!("{:?}", KeyCode::Char('p')),
            format!("{:?}", KeyCode::Char('r')),
        ],
        "every kept leg is a target"
    );

    // THE YIELD at 60: the tail legs give way whole — and the
    // presets leg's seat AHEAD of the row pair means the pair yields
    // first at this width (the yield is positional, the kept set
    // 52 cells). A yielded leg records no target (an invisible hint
    // is no target).
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(HintSurface::BareFooter, None, false, &mut hits);
    let line = bare_footer(
        &legs_over_a_cursor,
        Rect {
            x: 0,
            y: 9,
            width: 60,
            height: 1,
        },
        None,
        &mut sink,
    );
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(
        text,
        format!(
            "─══ q quit · ↑/↓ select · enter menu · space presets {}─",
            "═".repeat(6)
        ),
        "the tail yields before the chooser's leg"
    );
    let keys: Vec<String> = hits
        .iter()
        .map(|(_, hit)| match hit.key {
            KeyCode::Up => "up".to_owned(),
            KeyCode::Down => "down".to_owned(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        keys,
        vec![
            format!("{:?}", KeyCode::Char('q')),
            "up".to_owned(),
            "down".to_owned(),
            format!("{:?}", KeyCode::Enter),
            format!("{:?}", KeyCode::Char(' ')),
        ],
        "the yielded tail records nothing"
    );
}

/// THE SPACE LEG HIDES BELOW TWO PRESETS: the count is the gate — a
/// chooser of one has nothing to choose, and the footer never
/// advertises what cannot work (the keybind-table law). The rest of
/// the set keeps its order; the two-preset rows speak the standing
/// matrix (the pins above).
#[test]
fn the_space_leg_hides_below_two_presets() {
    let mut one = summary("api", State::Alive);
    one.presets = vec![crate::wire::PresetSummary {
        name: crate::entity::PresetName::new("default"),
        depends_on: Vec::new(),
        deferred: false,
    }];
    let legs = tabular_legs(2, Some(&one), 1);
    assert_eq!(
        legs,
        vec![
            ("q", "quit"),
            ("↑/↓", "select"),
            ("enter", "menu"),
            ("p", "pin"),
            ("r", "restart"),
            ("R", "revive"),
            ("D", "debug"),
        ],
        "the space leg vacates, the rest keep their order"
    );
}

/// THE VIM MOTIONS STAY OFF THE BARE LEGS: `h`/`j`/`k`/`l` are
/// silent aliases — the bare windows' key cells never speak them
/// (the tree's scroll and the table's walk ride the arrows alone in
/// the row's vocabulary; the vim keys answer the same arms without
/// a word). The scan rides both builders' whole sets.
#[test]
fn the_bare_legs_never_speak_the_vim_keys() {
    let mut alive = summary("api", State::Alive);
    alive.pinned = true;
    for legs in [
        tree_legs(0),
        tree_legs(1),
        tabular_legs(2, None, 0),
        tabular_legs(2, Some(&alive), 1),
        tabular_legs(0, Some(&alive), 0),
    ] {
        for (key, action) in legs {
            assert!(
                !matches!(key, "h" | "j" | "k" | "l"),
                "the bare legs never advertise the vim keys: {key} \
                 {action}"
            );
        }
    }
}
