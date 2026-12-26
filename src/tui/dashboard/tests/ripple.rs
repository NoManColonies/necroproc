//! The ripple's tests: the sketch's law over a 41-column row, the
//! spend, the reach's stretch, the sight's diff (the silent seed,
//! the arrival, the release, the stack and the newest tent), the
//! state families' tints, the washes (the tree's text sweeping from
//! its left edge, the table's seated strip from the middle, the
//! shared owner's every line), and the beat derived at the renders'
//! tail — the whole model without a terminal.

use std::time::Duration;
use std::time::Instant;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::style::Style;
use ratatui::widgets::Row;

use crate::entity::CrashReason;
use crate::entity::DegradedReason;
use crate::entity::State;
use crate::tui::dashboard::ripple;
use crate::tui::dashboard::ripple::Ripples;
use crate::tui::theme;

use super::super::tree::tree_rows_named;
use super::DashboardDriver;
use super::Membership;
use super::render_table_half;
use super::summary;

/// THE SKETCH'S LINE, one frame over a `width`-column strip: every
/// column's strength in permille, the wash's own mapping (`cx` the
/// strip's middle, `half` its half-width, `d100` the distance in
/// hundredths of a cell). The pins below read it — the same pure
/// arithmetic the wash speaks.
fn line(width: u16, n: u32) -> Vec<u16> {
    let (k, tip) = ripple::phase(n).expect("the frame paints");
    let half = i32::from(width / 2).max(1);
    let cx = i32::from(width / 2);
    (0..width)
        .map(|x| ripple::strength(tip, k, (i32::from(x) - cx).abs() * 2000 / half))
        .collect()
}

/// THE SKETCH IS THE LAW: frames 0–4 read EXACTLY the swell's
/// mountains rising 120‰ a frame to the 600 peak, the tent's slope
/// riding the swell (its outer rung falling out as the swell
/// narrows — three rungs at the summit); frame 5 the travel's first
/// W — `175 375 575 375 575 375 175`, the origin dimming behind the
/// passing front; frame 8 the double tent with the empty centre;
/// frame 23 two cells at 0.125 — columns 1 and 39, the tip carrying
/// its strength into the edge.
#[test]
fn the_sketch_is_the_law_on_a_forty_one_column_row() {
    let line41 = |n| line(41, n);
    assert_eq!(
        line41(0),
        {
            let mut v = vec![0u16; 41];
            v[20] = 120;
            v
        },
        "the swell's first rung: 0.12"
    );
    assert_eq!(
        line41(1)[19..22].to_vec(),
        [40, 240, 40].to_vec(),
        "the swell's second rung: 0.04 0.24 0.04"
    );
    assert_eq!(
        line41(2)[19..22].to_vec(),
        [160, 360, 160].to_vec(),
        "the swell's third rung: 0.16 0.36 0.16"
    );
    assert_eq!(
        line41(3)[18..23].to_vec(),
        [80, 280, 480, 280, 80].to_vec(),
        "the swell's fourth rung: 0.08 0.28 0.48 0.28 0.08"
    );
    assert_eq!(
        line41(4)[18..23].to_vec(),
        [200, 400, 600, 400, 200].to_vec(),
        "the swell's peak: 0.2 0.4 0.6 0.4 0.2 about the 0.6 summit"
    );
    assert!(line41(4)[..18].iter().all(|s| *s == 0) && line41(4)[23..].iter().all(|s| *s == 0));
    assert_eq!(
        line41(5)[16..25].to_vec(),
        [0, 175, 375, 575, 375, 575, 375, 175, 0].to_vec(),
        "frame 6 reads 0 0.175 0.375 0.575 0.375 0.575 0.375 0.175 0"
    );
    assert!(line41(5)[..16].iter().all(|s| *s == 0) && line41(5)[25..].iter().all(|s| *s == 0));
    assert_eq!(
        line41(8)[14..27].to_vec(),
        [100, 300, 500, 300, 100, 0, 0, 0, 100, 300, 500, 300, 100].to_vec(),
        "frame 9 reads the double tent at the 0.5 tip, the centre empty"
    );
    assert!(line41(8)[..14].iter().all(|s| *s == 0) && line41(8)[27..].iter().all(|s| *s == 0));
    let late = line41(23);
    assert_eq!(late[1], 125, "frame 24: column 1 at 0.125");
    assert_eq!(late[39], 125, "frame 24: column 39 at 0.125");
    assert!(
        late.iter()
            .enumerate()
            .all(|(x, s)| x == 1 || x == 39 || *s == 0),
        "frame 24 is its two edge cells alone: {late:?}"
    );
}

/// THE SPEND: the twenty-fifth frame paints nothing (the phase is
/// gone), the wash over a spent ripple leaves the strip untouched,
/// and `next_wake` past it is `None` — the beat goes silent.
#[test]
fn the_ripple_is_spent_at_the_twenty_fifth_frame() {
    assert_eq!(ripple::phase(23), Some((19, 125)), "the last painted frame");
    assert_eq!(ripple::phase(24), None, "spent at the twenty-fifth");

    let mut ripples = Ripples::new();
    let t0 = Instant::now();
    ripples.sight(&[summary("api", State::Alive)], t0);
    ripples.sight(
        &[summary("api", State::Crashed(CrashReason::Exited(Some(1))))],
        t0,
    );
    let mut buf = Buffer::empty(Rect::new(0, 0, 41, 1));
    let before: Vec<Color> = (0..41).map(|x| buf[(x, 0)].bg).collect();
    ripples.wash(
        &mut buf,
        Rect::new(0, 0, 41, 1),
        &crate::entity::ProcessName::new("api"),
        t0 + Duration::from_millis(384),
        ripple::Origin::Centre,
    );
    let after: Vec<Color> = (0..41).map(|x| buf[(x, 0)].bg).collect();
    assert_eq!(before, after, "the spent ripple paints nothing");
    assert_eq!(
        ripples.next_wake(t0 + Duration::from_millis(384)),
        None,
        "the beat is silent past the spend"
    );
    assert_eq!(
        ripples.next_wake(t0 + Duration::from_millis(383)),
        Some(t0 + Duration::from_millis(384)),
        "the heal wake is the last"
    );
}

/// THE REACH STRETCHES TO THE ROW'S EDGES: a 101-column strip maps
/// two-and-a-half columns a sketch cell (`half` 50), so frame 10's
/// front stands twelve and thirteen cells out (435‰ at columns 37,
/// 38, 62, 63, the inner shoulder 355 at 39 and 61, the centre and
/// the wake already empty); frame 23's last breath is three columns
/// a side at 0.07 0.15 0.07 (4–6 and 94–96), the edge columns zero —
/// and frame 24 no longer falls between the coarse columns: four
/// cells a side still carry the tip (5 85 85 5 at 1–4 and 96–99) —
/// the same flight on every terminal.
#[test]
fn the_reach_stretches_to_the_rows_edges() {
    let wide = line(101, 9);
    for column in [37, 38, 62, 63] {
        assert_eq!(wide[column], 435, "frame 10's front at column {column}");
    }
    assert_eq!(wide[50], 0, "the centre empty once the front travels");
    assert_eq!(wide[39], 355, "the inner shoulder at column 39");
    assert_eq!(wide[61], 355, "the inner shoulder at column 61");
    assert_eq!(wide[30], 0, "the wake empty at column 30");
    assert_eq!(wide[70], 0, "the wake empty at column 70");

    let breath = line(101, 22);
    assert_eq!(breath[4], 70, "frame 23's breath at column 4");
    assert_eq!(breath[5], 150, "frame 23's breath at column 5");
    assert_eq!(breath[6], 70, "frame 23's breath at column 6");
    assert_eq!(breath[94], 70, "frame 23's breath at column 94");
    assert_eq!(breath[95], 150, "frame 23's breath at column 95");
    assert_eq!(breath[96], 70, "frame 23's breath at column 96");
    assert_eq!(breath[0], 0, "the edge column zero");
    assert_eq!(breath[100], 0, "the far edge column zero");
    assert!(
        breath
            .iter()
            .enumerate()
            .all(|(x, s)| (4..=6).contains(&x) || (94..=96).contains(&x) || *s == 0),
        "frame 23 is its two three-cell breaths alone: {breath:?}"
    );
    let last = line(101, 23);
    for (column, want) in [
        (1usize, 5u16),
        (2, 85),
        (3, 85),
        (4, 5),
        (96, 5),
        (97, 85),
        (98, 85),
        (99, 5),
    ] {
        assert_eq!(
            last[column], want,
            "frame 24's carried tip at column {column}"
        );
    }
    assert_eq!(last[0], 0, "the edge column zero");
    assert_eq!(last[100], 0, "the far edge column zero");
    assert_eq!(last[5], 0, "inside the breath the wash stands");
    assert_eq!(last[95], 0, "inside the breath the wash stands");
}

/// THE SIGHT: the first paint seeds silently (a state that changed
/// before the dashboard was ever shown is no change), the same world
/// again births nothing, and a change births ONE ripple toward the
/// new state's tint, born at the sight's own `now`.
#[test]
fn the_first_paint_seeds_silently_and_a_change_ripples() {
    let mut ripples = Ripples::new();
    let t0 = Instant::now();
    ripples.sight(&[summary("api", State::Alive)], t0);
    assert_eq!(ripples.flying_count(), 0, "the first sight seeds silently");
    assert_eq!(ripples.next_wake(t0), None, "nothing flies");

    ripples.sight(
        &[summary("api", State::Alive)],
        t0 + Duration::from_millis(1),
    );
    assert_eq!(ripples.flying_count(), 0, "the same world ripples nothing");

    ripples.sight(
        &[summary("api", State::Crashed(CrashReason::Exited(Some(1))))],
        t0 + Duration::from_millis(2),
    );
    assert_eq!(ripples.flying_count(), 1, "ONE ripple per change");
    let (name, tint, born) = ripples.newest();
    assert_eq!(name.to_string(), "api");
    assert_eq!(tint, theme::crashed_backdrop(), "the corpse ripples red");
    assert_eq!(
        born,
        t0 + Duration::from_millis(2),
        "born at the sight's now"
    );
}

/// THE ARRIVAL AND THE RELEASE: a name absent from the sight ripples
/// on arrival (a config-apply addition is a change); a released name
/// is forgotten (its return ripples again).
#[test]
fn an_arrival_ripples_and_a_released_name_is_forgotten() {
    let mut ripples = Ripples::new();
    let t0 = Instant::now();
    ripples.sight(&[summary("api", State::Alive)], t0);
    assert_eq!(ripples.flying_count(), 0, "the seed");

    let world = [summary("api", State::Alive), summary("web", State::Alive)];
    ripples.sight(&world, t0 + Duration::from_millis(1));
    assert_eq!(ripples.flying_count(), 1, "the arrival ripples");
    assert_eq!(
        ripples.newest().0.to_string(),
        "web",
        "the newborn is the arrival's"
    );

    let world = [summary("api", State::Alive)];
    ripples.sight(&world, t0 + Duration::from_millis(2));
    assert_eq!(
        ripples.flying_count(),
        1,
        "the release forgets, the pile keeps"
    );

    let world = [summary("api", State::Alive), summary("web", State::Alive)];
    ripples.sight(&world, t0 + Duration::from_millis(3));
    assert_eq!(ripples.flying_count(), 2, "the return ripples again");
}

/// THE STACK AND THE NEWEST TENT: two changes 100ms apart — two
/// ripples fly — and where their tents share a column the YOUNGER
/// reads: red 240‰ at the centre, red 40‰ beside it, then the
/// elder's yellow alone (325, 525, 325, 125‰ outward, the tent dying
/// at six cells), nothing blended, the newborn's dim foot punching
/// through the elder's bright origin.
#[test]
fn changes_stack_and_the_newest_tent_wins() {
    let mut ripples = Ripples::new();
    let t0 = Instant::now();
    ripples.sight(&[summary("api", State::Alive)], t0);
    ripples.sight(
        &[summary("api", State::Degraded(DegradedReason::Check))],
        t0,
    );
    ripples.sight(
        &[summary("api", State::Crashed(CrashReason::Exited(Some(1))))],
        t0 + Duration::from_millis(100),
    );
    assert_eq!(ripples.flying_count(), 2, "every change births its own");

    // Read at t0 + 116ms: the elder in frame 7 (its front three
    // cells out, tip 525), the younger in frame 1 (the swell's
    // second rung, tip 240).
    let now = t0 + Duration::from_millis(116);
    let mut buf = Buffer::empty(Rect::new(0, 0, 41, 1));
    buf.set_style(buf.area, Style::new().bg(theme::page()));
    ripples.wash(
        &mut buf,
        Rect::new(0, 0, 41, 1),
        &crate::entity::ProcessName::new("api"),
        now,
        ripple::Origin::Centre,
    );
    let red = theme::crashed_backdrop();
    let yellow = theme::degraded_backdrop();
    let at = |x: u16| buf[(x, 0)].bg;
    assert_eq!(
        at(20),
        theme::mix(theme::page(), red, 240),
        "the newborn's centre"
    );
    for x in [19u16, 21] {
        assert_eq!(
            at(x),
            theme::mix(theme::page(), red, 40),
            "the newborn's first ring at {x}"
        );
    }
    let elder = [325u16, 525, 325, 125];
    for (step, permille) in elder.iter().enumerate() {
        let d = step as u16 + 2;
        for x in [20 - d, 20 + d] {
            assert_eq!(
                at(x),
                theme::mix(theme::page(), yellow, *permille),
                "the elder alone at {x}: {permille}‰"
            );
        }
    }
    for x in [14u16, 26] {
        assert_eq!(at(x), theme::page(), "the elder's tent dies at {x}");
    }
    assert_eq!(at(12), theme::page(), "beyond both tents the wash stands");
    assert_eq!(at(28), theme::page(), "beyond both tents the wash stands");
}

/// THE TINTS FOLLOW THE STATE FAMILIES: all twelve variants to the
/// five backdrops — alive green; the five `*-ing` states cyan; the
/// degraded run and the deps-failed hold yellow, beside each other;
/// the corpse red; the quiet and dying the comment grey.
#[test]
fn the_tints_follow_the_state_families() {
    let green = theme::alive_backdrop();
    let cyan = theme::working_backdrop();
    let yellow = theme::degraded_backdrop();
    let red = theme::crashed_backdrop();
    let grey = theme::dim_text();
    let cases: [(State, Color); 12] = [
        (State::Alive, green),
        (State::Summoning, cyan),
        (State::Rising, cyan),
        (State::RetryingDeps, cyan),
        (State::Restarting, cyan),
        (
            State::SwappingPreset(crate::entity::PresetName::new("pool")),
            cyan,
        ),
        (State::Degraded(DegradedReason::Check), yellow),
        (State::DepsFailed, yellow),
        (State::Crashed(CrashReason::Exited(Some(1))), red),
        (State::Idle, grey),
        (State::Banished, grey),
        (State::Dying, grey),
    ];
    for (state, want) in cases {
        assert_eq!(ripple::tint(&state), want, "the tint of {state:?}");
    }
}

/// THE WASH TINTS ONLY THE BACKDROP OF ITS ROW: the tree body 80
/// wide over the shared world — api's text twenty-one columns,
/// centered from column 28, rippling red at frame 4 (the swell's
/// peak) from its LEFT edge — column 28 the 600‰ peak, 29 at 410‰,
/// 30 at 220‰, 31 at 30‰, 32 on nothing, the air at 27 and 49 still
/// on the page's wash; the glyph's fg untouched; the separator
/// (nobody's line) and the rows above and below on the page's wash.
#[test]
fn the_wash_tints_only_the_backdrop_of_its_row() {
    let mut api = summary("api", State::Alive);
    api.pid = Some(1);
    let mut web = summary("web", State::Alive);
    web.pid = Some(2);
    let mut db = summary("db", State::Alive);
    db.pid = Some(3);
    let mut cache = summary("c", State::Alive);
    cache.pid = Some(4);
    db.depends_on = vec![crate::entity::ProcessName::new("c")];
    api.depends_on = vec![crate::entity::ProcessName::new("db")];
    web.depends_on = vec![crate::entity::ProcessName::new("db")];
    let world = [api, web, db, cache];

    // The rig: the sight seeds alive, the crash births the ripple,
    // the body renders at frame 4 (tip 800, the swell's peak).
    let mut ripples = Ripples::new();
    let t0 = Instant::now();
    ripples.sight(&world, t0);
    let crashed: Vec<crate::wire::ProcessSummary> = world
        .iter()
        .map(|row| {
            let mut row = row.clone();
            row.state = State::Crashed(CrashReason::Exited(Some(1)));
            row
        })
        .collect();
    ripples.sight(&crashed, t0);

    // The rig renders the ALIVE rows — the wash's strip law in
    // isolation: api's text twenty-one columns, the red ripple
    // washing exactly that extent, born at its left edge.
    let (rows, owners): (Vec<_>, Vec<_>) = tree_rows_named(
        &world,
        &[],
        None,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    )
    .into_iter()
    .unzip();
    let mut buf = Buffer::empty(Rect::new(0, 0, 80, 9));
    buf.set_style(buf.area, Style::new().bg(theme::page()));
    let mut scroll = 0usize;
    super::render_tree_body(
        &mut buf,
        Rect::new(0, 0, 80, 9),
        &rows,
        &owners,
        &mut scroll,
        None,
        &mut super::super::leaver::Leavers::new(),
        &ripples,
        t0 + Duration::from_millis(64),
    );

    // The geometry: the widest row 24 (db's reference), the pad 28,
    // api's text twenty-one columns — 28..48, its left edge 28; one
    // row of air above (the block floating mid-glass).
    let page = theme::page();
    let red = theme::crashed_backdrop();
    let at = |x: u16, y: u16| buf[(x, y)].bg;
    assert_eq!(
        at(28, 1),
        theme::mix(page, red, 600),
        "the text's left edge, the 0.6 peak"
    );
    assert_eq!(at(28, 1), Color::Rgb(169, 68, 73), "600‰'s own bytes");
    assert_eq!(at(29, 1), Color::Rgb(128, 60, 67), "410‰ beside it");
    assert_eq!(at(30, 1), Color::Rgb(87, 51, 61), "220‰ two out");
    assert_eq!(at(31, 1), Color::Rgb(46, 43, 55), "30‰ three out");
    for x in [32u16, 33, 37, 41, 47, 48] {
        assert_eq!(at(x, 1), page, "beyond the tent nothing at {x}");
    }
    assert_eq!(at(27, 1), page, "the pad's air untouched");
    assert_eq!(at(49, 1), page, "past the text's end untouched");
    assert_eq!(
        buf[(28, 1)].fg,
        Color::Green,
        "the glyph's fg untouched — only the bg moves"
    );
    assert_eq!(at(39, 0), page, "the row above on the wash");
    assert_eq!(at(39, 8), page, "the row below on the wash");

    // THE SEPARATOR: db's shared name promoted it — the dim line
    // between the roots and the promoted block is nobody's, and it
    // never washes.
    let separator_row = (0..rows.len())
        .find(|i| owners[*i].is_none())
        .expect("the shared owner promotes behind a separator") as u16
        + 1;
    assert_eq!(at(39, separator_row), page, "the separator never washes");
}

/// A TREE'S ROW IS ITS TEXT: two rows in one block — the short one
/// twenty-one columns, the long one forty-one, both from column 19 —
/// each rippling from its OWN left edge at frame 4 (the 600‰ peak at
/// the text's first column, the tent falling rightward), neither
/// line tinted anywhere else; and a nested row's ripple begins at
/// its glyph, its two-cell indent on the page's wash.
#[test]
fn a_trees_row_is_its_text() {
    let mut api = summary("api", State::Alive);
    api.pid = Some(1);
    let mut long = summary("prototype-production-99", State::Alive);
    long.pid = Some(1);
    let mut z = summary("z", State::Alive);
    z.pid = None;
    long.depends_on = vec![crate::entity::ProcessName::new("z")];
    let world = [api, long, z];

    let mut ripples = Ripples::new();
    let t0 = Instant::now();
    ripples.sight(&world, t0);
    let crashed: Vec<crate::wire::ProcessSummary> = world
        .iter()
        .map(|row| {
            let mut row = row.clone();
            row.state = State::Crashed(CrashReason::Exited(Some(1)));
            row
        })
        .collect();
    ripples.sight(&crashed, t0);

    // The rig renders the ALIVE rows — the short text twenty-one
    // columns, the long forty-one, the ripple washing each extent
    // from its own left edge.
    let (rows, owners): (Vec<_>, Vec<_>) = tree_rows_named(
        &world,
        &[],
        None,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    )
    .into_iter()
    .unzip();
    let mut buf = Buffer::empty(Rect::new(0, 0, 80, 7));
    buf.set_style(buf.area, Style::new().bg(theme::page()));
    let mut scroll = 0usize;
    super::render_tree_body(
        &mut buf,
        Rect::new(0, 0, 80, 7),
        &rows,
        &owners,
        &mut scroll,
        None,
        &mut super::super::leaver::Leavers::new(),
        &ripples,
        t0 + Duration::from_millis(64),
    );

    // The block: the widest row 41 → pad 19 — both plain rows start
    // at column 19; two rows of air open the view (api 2, long 3,
    // the nested z 4).
    let page = theme::page();
    let red = theme::crashed_backdrop();
    let rung = |x: u16, y: u16, permille: u16| {
        assert_eq!(
            buf[(x, y)].bg,
            theme::mix(page, red, permille),
            "{permille}‰ at column {x}, row {y}"
        );
    };
    // THE SHORT ROW: twenty-one columns from 19, left edge 19 — the
    // peak and three falling rungs at 19–22: 0.6 0.41 0.22 0.03.
    rung(19, 2, 600);
    rung(20, 2, 410);
    rung(21, 2, 220);
    rung(22, 2, 30);
    for x in [23u16, 28, 32, 38] {
        assert_eq!(buf[(x, 2)].bg, page, "the short line untouched at {x}");
    }
    // THE LONG ROW: forty-one columns from 19, left edge 19 — the
    // peak and six falling rungs at 19–25 (2000/41 ≈ 48 hundredths
    // a column).
    for (i, permille) in [600u16, 504, 406, 308, 210, 114, 16].iter().enumerate() {
        rung(19 + i as u16, 3, *permille);
    }
    for x in [26u16, 34, 44, 59] {
        assert_eq!(buf[(x, 3)].bg, page, "the long line untouched at {x}");
    }
    // THE NESTED ROW: its text eleven columns from column 21 (the
    // two-cell indent on the page's wash), left edge 21 — 2000/11 ≈
    // 181 hundredths a column, the tent dying inside the text.
    for x in [19u16, 20] {
        assert_eq!(buf[(x, 4)].bg, page, "the indent on the wash at {x}");
    }
    rung(21, 4, 600);
    rung(22, 4, 238);
    for x in [23u16, 28, 31] {
        assert_eq!(buf[(x, 4)].bg, page, "beyond the nested tent at {x}");
    }
}

/// THE TABLE WASHES THE SEATED STRIP WHOLE: the body 100 wide, row 1
/// (the floor's stripe) rippling red at frame 4 — column 50 the
/// 600‰ peak off the floor, each column outward 80‰ less, the tent
/// dying at columns 42 and 58 (was 40 and 60), the gutter and the
/// gaps graded like the facts, the hovered row's cyan `>` still
/// cyan, and the even row's stripe untouched.
#[test]
fn the_table_washes_the_seated_strip_whole() {
    let mut api = summary("api", State::Alive);
    api.pid = Some(1);
    let mut web = summary("web", State::Alive);
    web.pid = Some(2);
    let mut db = summary("db", State::Alive);
    db.pid = Some(3);
    let world = [api, web, db];
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world, 0, Vec::new());
    let t0 = Instant::now();
    driver.ripples.sight(&world, t0);
    // db alone changes — the catalog's row 1 (name-sorted), the
    // floor's stripe — so ONLY its strip washes.
    let mut crashed = world.clone();
    crashed[1].state = State::Crashed(CrashReason::Exited(Some(1)));
    driver.ripples.sight(&crashed, t0);

    // The half's own face: the rule, the header, the striped rows —
    // row 1 hovered (the cyan marks), row 0 selected (the yellow).
    let catalog: Vec<_> = crashed
        .iter()
        .map(crate::tui::dashboard::Entry::Process)
        .collect();
    let rows: Vec<Row<'static>> = super::table_rows(
        &catalog,
        &crate::wire::StatsFrame::unsampled(),
        &crate::cli::glyphs::Glyphs::ASCII,
        Some(0),
        Some(1),
        true,
    );
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    let mut buf = Buffer::empty(Rect::new(0, 0, 100, 5));
    buf.set_style(buf.area, Style::new().bg(theme::page()));
    render_table_half(
        &mut buf,
        Rect::new(0, 0, 100, 5),
        ratatui::text::Line::from("processes"),
        super::table_header(true),
        rows,
        &catalog,
        (10, 7),
        &mut driver,
        &mut sink,
        t0 + Duration::from_millis(64),
    );

    // Row 1's screen row: the rule spends row 0, the header row 1,
    // the data rows 2.. — row 1 at y 3, the body's FULL width its
    // strip (cx 50, half 50: 40 hundredths a column).
    let page = theme::page();
    let red = theme::crashed_backdrop();
    let floor = theme::panel();
    let stripe = theme::panel_stripe();
    let at = |x: u16, y: u16| buf[(x, y)].bg;
    assert_eq!(
        at(50, 3),
        theme::mix(floor, red, 600),
        "the 0.6 peak off the floor at the middle"
    );
    assert_eq!(at(49, 3), theme::mix(floor, red, 520), "520‰ beside it");
    assert_eq!(at(48, 3), theme::mix(floor, red, 440), "440‰ two out");
    assert_eq!(
        at(52, 3),
        theme::mix(floor, red, 440),
        "the grade rides both ways"
    );
    assert_eq!(
        at(44, 3),
        theme::mix(floor, red, 120),
        "the tent's shoulder at 44"
    );
    assert_eq!(
        at(56, 3),
        theme::mix(floor, red, 120),
        "the tent's shoulder at 56"
    );
    assert_eq!(
        at(43, 3),
        theme::mix(floor, red, 40),
        "the tent's edge at 43"
    );
    assert_eq!(
        at(57, 3),
        theme::mix(floor, red, 40),
        "the tent's edge at 57"
    );
    assert_eq!(at(42, 3), floor, "the tent dies at column 42");
    assert_eq!(at(58, 3), floor, "the tent dies at column 58");
    assert_eq!(at(0, 3), floor, "the gutter's column zero at the edge");
    assert_eq!(at(99, 3), floor, "the far edge untouched");
    assert_eq!(
        buf[(0, 3)].fg,
        theme::working(),
        "the hovered row's cyan `>` still cyan"
    );
    assert_eq!(at(50, 2), stripe, "the even row's stripe untouched");
    assert_eq!(at(50, 4), page, "past the body's glass untouched");
    assert_eq!(at(50, 0), page, "the rule's row untouched");
    assert_eq!(
        at(50, 1),
        theme::panel(),
        "the header's row rides the floor"
    );
}

/// EVERY LINE OF A SHARED OWNER RIPPLES: db under two referents
/// (api and web) — a shallow line under each — and its single change
/// washes BOTH, each over its own text (its own left edge), while
/// the referents' own lines (no change, no ripple) stay on the wash.
#[test]
fn every_line_of_a_shared_owner_ripples() {
    let mut api = summary("api", State::Alive);
    api.pid = Some(1);
    let mut web = summary("web", State::Alive);
    web.pid = Some(2);
    let mut db = summary("db", State::Alive);
    db.pid = Some(3);
    api.depends_on = vec![crate::entity::ProcessName::new("db")];
    web.depends_on = vec![crate::entity::ProcessName::new("db")];
    let world = [api, web, db];

    let mut ripples = Ripples::new();
    let t0 = Instant::now();
    ripples.sight(&world, t0);
    // db alone changes: ONE ripple, both its lines answer it.
    let mut crashed = world.clone();
    crashed[2].state = State::Crashed(CrashReason::Exited(Some(1)));
    ripples.sight(&crashed, t0);
    assert_eq!(ripples.flying_count(), 1, "one change, one ripple");

    // The rig renders the ALIVE rows — db's single change washes both
    // its shallow lines' own extents.
    let (rows, owners): (Vec<_>, Vec<_>) = tree_rows_named(
        &world,
        &[],
        None,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    )
    .into_iter()
    .unzip();
    let mut buf = Buffer::empty(Rect::new(0, 0, 80, 9));
    buf.set_style(buf.area, Style::new().bg(theme::page()));
    let mut scroll = 0usize;
    super::render_tree_body(
        &mut buf,
        Rect::new(0, 0, 80, 9),
        &rows,
        &owners,
        &mut scroll,
        None,
        &mut super::super::leaver::Leavers::new(),
        &ripples,
        t0 + Duration::from_millis(64),
    );

    // The walk: api (depth 0), db shallow under it (depth 1), web
    // (depth 0), db shallow under web (depth 1). Two rows of air
    // open the view. Both start at column 30; the second line's
    // two extra cells change the slope of its wash.
    let air = (9 - rows.len()) / 2;
    let db_rows: Vec<u16> = (0..owners.len())
        .filter(|i| {
            owners[*i]
                .as_ref()
                .is_some_and(|name| name.to_string() == "db")
        })
        .map(|i| air as u16 + i as u16)
        .collect();
    assert_eq!(db_rows.len(), 2, "db renders shallow under each referent");
    let red = theme::crashed_backdrop();
    let page = theme::page();
    for (y, rung) in db_rows.iter().zip([400, 420]) {
        assert_eq!(
            buf[(30, *y)].bg,
            theme::mix(page, red, 600),
            "db's line washes from its own left edge at {y}"
        );
        assert_eq!(
            buf[(31, *y)].bg,
            theme::mix(page, red, rung),
            "the first falling rung at {y}"
        );
        assert_eq!(
            buf[(29, *y)].bg,
            page,
            "db's tents never reach the pad at {y}"
        );
        assert_eq!(
            buf[(35, *y)].bg,
            page,
            "the tent dies inside the text at {y}"
        );
    }
    // The referents' lines: no change, no ripple, the wash whole.
    assert_eq!(buf[(41, air as u16)].bg, page, "api's line unwashed");
    assert_eq!(buf[(41, air as u16 + 2)].bg, page, "web's line unwashed");
}

/// THE FRAME BEAT DERIVES AT THE RENDERS' TAIL: `next_wake` answers
/// the next 16ms boundary (t0 + 16ms; t0 + 64ms three frames in),
/// `None` twenty-four frames in; a second ripple 100ms later holds
/// the pile at two with the ELDER's boundary answering while it
/// lives, and a spent ripple leaves it at the next sight;
/// `activate()` clears the stored deadline.
#[test]
fn the_frame_beat_derives_at_the_renders_tail() {
    let mut ripples = Ripples::new();
    let t0 = Instant::now();
    ripples.sight(&[summary("api", State::Alive)], t0);
    ripples.sight(
        &[summary("api", State::Crashed(CrashReason::Exited(Some(1))))],
        t0,
    );
    assert_eq!(
        ripples.next_wake(t0),
        Some(t0 + Duration::from_millis(16)),
        "the first boundary"
    );
    assert_eq!(
        ripples.next_wake(t0 + Duration::from_millis(48)),
        Some(t0 + Duration::from_millis(64)),
        "three frames in, the fourth's boundary"
    );
    assert_eq!(
        ripples.next_wake(t0 + Duration::from_millis(384)),
        None,
        "none past the spend"
    );

    // A second change 100ms later: the pile holds both, the elder's
    // boundary the earlier.
    ripples.sight(
        &[summary("api", State::Alive)],
        t0 + Duration::from_millis(100),
    );
    assert_eq!(ripples.flying_count(), 2, "the pile holds both");
    assert_eq!(
        ripples.next_wake(t0 + Duration::from_millis(100)),
        Some(t0 + Duration::from_millis(112)),
        "the elder's boundary answers while it lives"
    );

    // The sight prunes the spent: past 400ms the elder is gone, the
    // younger (born t0+100, spent at t0+484) flies on — its next
    // boundary the frame math's own (frame 18 in, the nineteenth's).
    ripples.sight(
        &[summary("api", State::Alive)],
        t0 + Duration::from_millis(400),
    );
    assert_eq!(ripples.flying_count(), 1, "the spent left at the sight");
    assert_eq!(
        ripples.next_wake(t0 + Duration::from_millis(400)),
        Some(t0 + Duration::from_millis(404)),
        "the younger's boundary stands"
    );

    // The driver's seat: the deadline stored, the activation's
    // disarm clearing it (a standing instant would fire hot on
    // return).
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    driver.ripple_at = Some(tokio::time::Instant::from_std(t0));
    driver.activate(&[], 0);
    assert_eq!(driver.ripple_at, None, "the activation disarms");
}
