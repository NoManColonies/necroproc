//! The dashboard's verb E2Es — the selected row's own menu and the
//! row quick verbs — split beside the rest of the dashboard's
//! E2Es (the house tests-file pattern; the file law).

use super::*;

/// THE SELECTION AND ITS MENU: Down lights the table's cursor and
/// walks it, Enter opens the row's verb menu — the corpse's glass
/// carries the GLOBAL batch rite, the pinned alive's carries the
/// unpin flip — Esc closes (the cursor stays), and Enter on
/// `view output` is the procs modal's path: the pane selects and
/// opens. The footer speaks `enter menu` — the dashboard's one
/// advertised dispatch.
#[test]
fn the_selection_opens_the_menu_and_view_output_opens_the_pane() {
    let dir = temp_dir("dashboard-menu");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: the two livers up, the
    // crasher dead on schedule — the menu's verdicts speak over the
    // finished truth.
    post_json(&socket, "/pin", r#"{"names":["api","postgres","crasher"]}"#);
    for name in ["api", "postgres"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }
    wait_process(&socket, "crasher", |row| {
        row["state"].is_object() && !row["state"]["crashed"].is_null()
    });

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["[1] dashboard · [2] monitor: api"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE CORPSE'S GLASS: the BOOT owns the table's arrows — the
    // flip's own needle, the table's rule speaking `↑/↓ select` from
    // the landing (the footer keeps ONE line on both halves; the
    // halves' differences live at the rule) — then three Downs walk
    // the cursor to crasher (name-sorted: api, banisher, crasher),
    // Enter opens the state's verdict — the quintet with the batch
    // rite last.
    wait_tall(&captured, &["↑/↓ select"]);
    writer
        .write_all(b"\x1b[B\x1b[B\x1b[B")
        .expect("walk Down to crasher");
    writer.write_all(b"\r").expect("Enter opens the menu");
    wait_tall(&captured, &["╓ crasher ", "1 view output", "5 revive"]);

    // THE FOOTER'S TRUTH UNDER THE GLASS: the verb menu is
    // non-toggleable, so the footer blanks whole — nothing it names
    // answers while the menu owns the keys (the in-panel hints hide
    // by the same law — the menu glass covers the rule, and the
    // needles below watch only the last row). The read rides the
    // window's TRUE geometry (42×80): the plain decoder replays the
    // tall stream on a 24-row grid, and its last line is a
    // mid-screen row that only sometimes reads blank.
    let under = tall_screen(&captured);
    let footer = footer_text_at(&captured, 42, 80);
    assert_eq!(footer, "", "the verb menu blanks the footer: {under:?}");

    // ESC CLOSES: the glass leaves, the cursor keeps its row.
    writer.write_all(b"\x1b").expect("Esc closes the menu");
    wait_tall_gone(&captured, "1 view output");

    // THE WALK BACK: two Ups re-seat api's row; Enter opens the
    // pinned flip's verdict (unpin rides where the bit is set).
    writer.write_all(b"\x1b[A\x1b[A").expect("walk Up to api");
    writer.write_all(b"\r").expect("Enter reopens the menu");
    wait_tall(&captured, &["╓ api ", "2 unpin", "4 restart"]);

    // THE QUIET DISPATCH: `4` jumps to restart, Enter fires — the
    // menu closes, the walk runs, and NO dialog rises. The tree
    // above speaks the walk (its in-flight rows throbbing); the
    // dialog never self-closes, so its title being absent AFTER the
    // wire's own conclusion proves it never rose at all.
    writer
        .write_all(b"4\r")
        .expect("jump to restart and fire it");
    wait_tall_gone(&captured, "╓ api ");
    wait_process(&socket, "api", |row| {
        row["state"] == "alive" && row["restarts"] == 1
    });
    let settled_screen = tall_screen(&captured);
    assert!(
        !settled_screen.contains("restart · api"),
        "the menu's verb walked quietly — no dialog ever rose: {settled_screen:?}"
    );

    // THE LOUD VERB: the menu reopens on the still-selected row, and
    // Enter on `1 view output` — the procs modal's path. The pane
    // selects and opens on the monitor screen.
    writer.write_all(b"\r").expect("Enter reopens the menu");
    wait_tall(&captured, &["╓ api ", "1 view output"]);
    writer.write_all(b"\r").expect("Enter fires view output");
    wait_slide_landed();
    wait_tall(&captured, &["[2] monitor: api", "─══ api * · alive"]);

    // The farewell.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DASHBOARD'S GLOBALS: `R` fires the batch rite from the
/// dashboard QUIETLY (daemon-wide — no chosen pane needed; the walk
/// speaks through the tree's throbbing rows, no dialog), `z` holds
/// still here (the freeze is the monitor's own key — the dashboard
/// keeps painting), and the TABLE half advertises its selection walk
/// and its menu key only while it owns the focus (the keybind-table
/// law: the hint never lies).
#[test]
fn the_dashboard_fires_the_batch_holds_still_and_hints_the_selection() {
    let dir = temp_dir("dashboard-verbs");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: the two livers up, the
    // crasher dead on schedule — the census speaks on the landing.
    post_json(&socket, "/pin", r#"{"names":["api","postgres","crasher"]}"#);
    for name in ["api", "postgres"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }
    wait_process(&socket, "crasher", |row| {
        row["state"].is_object() && !row["state"]["crashed"].is_null()
    });

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 100, &[], &[]);
    wait_screen_at(&captured, 42, 100, "[1] dashboard · [2] monitor: api");

    // THE CENSUS CHROME: the horde's crashed bucket, the footer's
    // batch leg — and the table's rule SPEAKING `↑/↓ select` from
    // the landing (the boot's table owns the arrows — the flip's
    // needle: the hint speaks where the verb can work). The window
    // rides WIDE (100 cols): the hint leg claims the budget first
    // now, so the batch leg needs the room to hold its cells beside
    // it — at 80 the leg yields (the scarcest cells go to the hint),
    // the census bucket alone speaking the corpses.
    wait_screen_at(&captured, 42, 100, "◉ 1 crashed");
    wait_screen_at(&captured, 42, 100, "R revive");
    wait_screen_at(&captured, 42, 100, "↑/↓ select");

    let mut writer = master.take_writer().expect("take the pty writer");

    // `z` HERE: inert — the dashboard keeps painting (the freeze is
    // the monitor's own; the footer standing after the beat is the
    // proof).
    writer.write_all(b"z").expect("type z into the dashboard");
    std::thread::sleep(std::time::Duration::from_millis(400));
    let screen = screen_text_at(&captured, 42, 100);
    assert!(
        screen
            .lines()
            .any(|line| line.contains("memory") && line.trim_end().ends_with("disk"))
    );
    assert!(
        screen.contains("q quit · tab procs") || screen.contains("q quit"),
        "z holds still on the dashboard — no freeze rose: {screen:?}"
    );

    // TAB: the tree takes the arrows — the table's select hint
    // retires whole (the hint never lies: no verb, no leg); TAB
    // again and the arrows come home.
    writer.write_all(b"\t").expect("Tab hands the arrows over");
    wait_screen_gone_at(&captured, 42, 100, "↑/↓ select");
    writer.write_all(b"\t").expect("Tab takes the arrows back");
    wait_screen_at(&captured, 42, 100, "↑/↓ select");
    writer
        .write_all(b"\x1b[B")
        .expect("Down walks the selection");

    // THE WALK SEATS THE CURSOR — and the menu hint joins the walk's,
    // the row verbs behind them (api's Alive row: the gate open —
    // Enter answers wherever the cursor exists, `p` its pin summon,
    // `r` the uniform restart).
    wait_tall(
        &captured,
        &["↑/↓ select · / search · enter menu · space presets · p unpin · r restart"],
    );

    // THE MODAL'S TRUTH REACHES THE PANEL: `?` raises the keybind
    // catalog over the dashboard — a modal owns the keys, so the
    // table's hint slot hides whole (the arrows and Enter answer the
    // catalog now) and the footer keeps only the catalog's own leg.
    // Esc returns both.
    writer.write_all(b"?").expect("type ? into the window");
    wait_screen_at(&captured, 42, 100, " keybinds ");
    let under = screen_text_at(&captured, 42, 100);
    assert!(
        !under.contains("↑/↓ select") && !under.contains("enter menu"),
        "the modal hides the panel's hints: {under:?}"
    );
    let footer = footer_text_at(&captured, 42, 100);
    assert_eq!(
        footer, "? hint",
        "the catalog's own leg is the footer's whole truth: {footer:?}"
    );
    writer.write_all(b"\x1b").expect("Esc closes the catalog");
    wait_screen_gone_at(&captured, 42, 100, " keybinds ");
    wait_tall(
        &captured,
        &["↑/↓ select · / search · enter menu · space presets · p unpin · r restart"],
    );

    // TAB BACK: BOTH hints leave — the tree owns the arrows and its
    // Enter is unmapped (the menu is the table half's key); the
    // cursor persists, waiting for the table's focus to speak again.
    writer.write_all(b"\t").expect("Tab takes the arrows back");
    wait_screen_gone_at(&captured, 42, 100, "↑/↓ select");
    wait_screen_gone_at(&captured, 42, 100, "enter menu");

    // THE BATCH, FROM THE DASHBOARD — QUIET NOW, BY ITS CONFIRM: the
    // glass asks over the dashboard, the walk up plus Enter fires the
    // walk — R walks the corpse back but NO dialog rises (the tree
    // half IS the progress view — its rows throb the walk); the
    // wire's own conclusion is the proof. The confirm blanks the
    // footer while it asks (the non-toggleable law).
    writer.write_all(b"R").expect("type R into the dashboard");
    wait_screen_at(&captured, 42, 100, "revive every crashed process?");
    wait_screen_at(&captured, 42, 100, "> cancel");
    let under = screen_text_at(&captured, 42, 100);
    let footer = footer_text_at(&captured, 42, 100);
    assert_eq!(footer, "", "the confirm glass blanks the footer: {under:?}");
    wait_screen_at(&captured, 42, 100, "revive every crashed process?");
    wait_screen_at(&captured, 42, 100, "> cancel");
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_screen_at(&captured, 42, 100, "> confirm");
    writer.write_all(b"\r").expect("type enter into the window");
    wait_process(&socket, "crasher", |row| row["state"] == "alive");
    wait_screen_gone_at(&captured, 42, 100, "◉ 1 crashed");
    wait_screen_gone_at(&captured, 42, 100, "R revive");
    let settled_screen = screen_text_at(&captured, 42, 100);
    assert!(
        !settled_screen.contains("batch revive"),
        "the dashboard's batch rite walked quietly — no dialog ever rose: {settled_screen:?}"
    );

    // The farewell.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE TABLE'S ROW QUICK VERBS: over a seated row the rule speaks
/// the pin and restart legs behind the nav set, each its own gate —
/// the PINNED liver speaks the release, the AT-REST idler speaks the
/// summon and hides the restart leg whole, and `p` over it summons
/// (the thumbtack rides the row, the leg flipping to the release).
/// A killed row's `r` revives — the label UNIFORM over the corpse —
/// the walk running QUIETLY (no dialog over the table — the row
/// throbs its own walk; the wire's own conclusion the proof).
#[test]
fn the_table_rows_quick_verbs_pin_and_restart_in_place() {
    let dir = temp_dir("row-verbs");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: the livers up, the
    // crasher dead on schedule — the verbs' gates speak over the
    // finished truth.
    post_json(&socket, "/pin", r#"{"names":["api","postgres","crasher"]}"#);
    for name in ["api", "postgres"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }
    wait_process(&socket, "crasher", |row| {
        row["state"].is_object() && !row["state"]["crashed"].is_null()
    });

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["[1] dashboard · [2] monitor: api"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // WALK: the BOOT owns the table's arrows (the flip), one Down
    // seats api's row — the PINNED liver's rule speaks the release
    // behind the nav set. AT 80 COLS the slot truncates (the rule's
    // own law — the cut rides the budget, `r restart`'s tail first):
    // the needle speaks the fitting truth.
    wait_tall(&captured, &["↑/↓ select"]);
    writer.write_all(b"\x1b[B").expect("Down seats api's row");
    wait_tall(
        &captured,
        &["↑/↓ select · / search · enter menu · space presets · p unpin · r resta"],
    );

    // THE AT-REST SHAPE: three Downs seat the idler — the pin leg
    // speaks the summon and the restart leg HIDES (the daemon's gate
    // would not take the call on an Idle row).
    writer
        .write_all(b"\x1b[B\x1b[B\x1b[B")
        .expect("three Downs walk to the idler");
    wait_tall(
        &captured,
        &["↑/↓ select · / search · enter menu · space presets · p pin ════════════════─"],
    );

    // `p` ASKS AND SUMMONS: the glass names the row, the walk up plus
    // Enter fires — the glass closes behind the verb, the idler comes
    // alive, the thumbtack rides the row (the yellow gutter leading
    // the pin cell), and the rule's leg flips to the release (the
    // gate's restart leg joining with the life).
    writer.write_all(b"p").expect("p asks the summon");
    wait_tall(&captured, &["pin \"idler\"?"]);
    writer.write_all(b"\x1b[A").expect("walk up to the confirm");
    writer.write_all(b"\r").expect("Enter fires the pin");
    wait_tall_gone(&captured, "pin \"idler\"?");
    wait_process(&socket, "idler", |row| row["state"] == "alive");
    let start = Instant::now();
    loop {
        let pinned = tall_screen(&captured)
            .lines()
            .any(|line| line.starts_with("> * idler "));
        if pinned {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the thumbtack never rode the idler's row: {:?}",
            tall_screen(&captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    wait_tall(
        &captured,
        &["↑/↓ select · / search · enter menu · space presets · p unpin · r resta"],
    );

    // THE WALK TO THE CORPSE: one Up re-seats crasher — the rule
    // keeps the UNIFORM restart leg over the corpse (the rule-slot
    // law: the label `restart` even where the walk revives; the
    // menu rows keep their per-state faces).
    writer
        .write_all(b"\x1b[A")
        .expect("Up walks back to crasher");
    wait_tall(
        &captured,
        &["↑/↓ select · / search · enter menu · space presets · p unpin · r resta"],
    );

    // `r` REVIVES THE CORPSE: the glass asks after the row, Enter
    // fires — the walk runs quietly (no dialog ever rises; the
    // wire's conclusion the proof).
    writer.write_all(b"r").expect("r asks the restart");
    wait_tall(&captured, &["restart \"crasher\"?"]);
    writer.write_all(b"\x1b[A").expect("walk up to the confirm");
    writer.write_all(b"\r").expect("Enter fires the restart");
    wait_tall_gone(&captured, "restart \"crasher\"?");
    wait_process(&socket, "crasher", |row| row["state"] == "alive");
    let settled_screen = tall_screen(&captured);
    assert!(
        !settled_screen.contains("restart · crasher"),
        "the row verb walked quietly — no dialog ever rose: {settled_screen:?}"
    );

    // The farewell.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SEATED CHOOSER: `space` on the walked row raises the same
/// presets glass the monitor's pane raises — bound to the ROW's
/// name, SEATED on the row (the glass's top border ON the row's own
/// screen line), the rule's `space presets` leg leading the row
/// verbs. Enter on a fresh preset swaps IN PLACE — the walk rides
/// the tab split's quiet half (no dialog ever rises; the seated row
/// throbs its own swap) and the row's preset cell flips.
#[test]
fn the_seated_row_space_opens_the_presets_chooser_and_the_swap_walks_quiet() {
    let dir = temp_dir("presets");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let yaml = std::fs::read_to_string(&config).unwrap().replace(
        "  - name: crasher",
        "        on_restart:\n          - cmd: /bin/sh\n            args: [-c, 'until test -f go; do sleep 0.05; done']\n            timeout: 30s\n      - name: solo\n        cmd: /bin/sleep\n        args: [60]\n  - name: crasher",
    );
    std::fs::write(&config, yaml).unwrap();
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: postgres alive under its
    // default preset — the swap's own row.
    post_json(&socket, "/pin", r#"{"names":["api","postgres","crasher"]}"#);
    for name in ["api", "postgres"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }
    wait_process(&socket, "crasher", |row| {
        row["state"].is_object() && !row["state"]["crashed"].is_null()
    });

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["[1] dashboard · [2] monitor: api"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // WALK: the BOOT owns the table's arrows (the flip), five Downs
    // seat postgres (name-sorted row 4) — the
    // rule speaks the chooser's leg ahead of the row verbs (the
    // monitor rule's own face), the pin release beside it (the world
    // pre-pinned the row).
    wait_tall(&captured, &["↑/↓ select"]);
    writer
        .write_all(b"\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B")
        .expect("five Downs walk to postgres");
    wait_tall(
        &captured,
        &["↑/↓ select · / search · enter menu · space presets · p unpin · r resta"],
    );

    // THE SEAT: the row's own screen line, read before the glass —
    // the house helper searches BELOW the header (the tree names the
    // processes too; the region tells them apart). `table_row_of`
    // hands back the 1-based SGR row; the line index is one less.
    let row_line = table_row_of(&captured, "postgres") as usize - 1;

    // `space` RAISES THE CHOOSER, SEATED: the title's border row is
    // the row's own line.
    writer.write_all(b" ").expect("space raises the chooser");
    wait_tall(&captured, &["╓ presets · postgres "]);
    let title_line = tall_screen(&captured)
        .lines()
        .position(|line| line.contains("╓ presets · postgres "))
        .expect("the seated chooser is on the screen");
    assert_eq!(
        title_line, row_line,
        "the glass seats on the row that opened it"
    );

    // THE SWAP: Down walks to `pool`, Enter fires — the chooser
    // closes behind the verb and NO dialog ever rises (the quiet
    // half of the tab split; the row throbs its own walk). The row's
    // preset cell flips to the fresh preset.
    writer.write_all(b"\x1b[B").expect("Down walks to pool");
    writer.write_all(b"\r").expect("Enter fires the swap");
    wait_tall_gone(&captured, "╓ presets · postgres ");
    wait_process(&socket, "postgres", |row| {
        row["state"]["swapping-preset"] == "pool"
    });
    // A second Enter while the first gate is held must speak in the
    // footer without announcing solo in the table.
    writer.write_all(b" ").unwrap();
    wait_tall(&captured, &["╓ presets · postgres "]);
    writer.write_all(b"\x1b[B\x1b[B\r").unwrap();
    wait_tall(&captured, &["postgres is swapping to pool"]);
    assert!(
        !tall_screen(&captured)
            .lines()
            .nth(row_line)
            .unwrap()
            .contains("solo")
    );
    std::fs::write(dir.join("go"), "").unwrap();
    wait_process(&socket, "postgres", |row| {
        row["active_preset"] == "pool" && row["state"] == "alive"
    });
    wait_tall(&captured, &["pool"]);
    let settled_screen = tall_screen(&captured);
    assert!(
        !settled_screen.contains("pin · postgres"),
        "the swap walked quietly — no dialog ever rose: {settled_screen:?}"
    );
    writer.write_all(b" ").unwrap();
    wait_tall(&captured, &["╓ presets · postgres "]);
    writer.write_all(b"\x1b[B\r").unwrap();
    wait_process(&socket, "postgres", |row| {
        row["active_preset"] == "solo" && row["state"] == "alive"
    });
    wait_tall_gone(&captured, "╓ presets · postgres ");
    wait_tall(&captured, &["solo"]);

    // The farewell.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FIELD'S RECEDE: the verb menu up dims the page outside its
/// glass — every cell the rect doesn't cover, the footer row's
/// included — and Esc brightens the field again. The raw capture is
/// the witness: the dim face's own SGR (the one voice the field
/// recedes to, never spoken at rest) rides the menu's frames, and
/// the post-close repaint speaks the footer's own bytes without it.
#[test]
fn the_verb_menu_dims_a_footer_cell_and_esc_brightens_it() {
    let dir = temp_dir("dashboard-field");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: the two livers up, the
    // crasher dead on schedule — the menu's verdicts speak over the
    // finished truth.
    post_json(&socket, "/pin", r#"{"names":["api","postgres","crasher"]}"#);
    for name in ["api", "postgres"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }
    wait_process(&socket, "crasher", |row| {
        row["state"].is_object() && !row["state"]["crashed"].is_null()
    });

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["[1] dashboard · [2] monitor: api"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // AT REST: mark the capture. The dim voice is nowhere in the
    // page's own speech — the needle below is the field's alone.
    let rest = captured.lock().expect("the capture").len();

    // THE MENU RISES: the BOOT owns the table's arrows (the flip),
    // Down lights the cursor on api (row 0 — one press, the row
    // stays), Enter opens the row's verb menu.
    wait_tall(&captured, &["↑/↓ select"]);
    writer.write_all(b"\x1b[B").expect("Down lights the cursor");
    writer.write_all(b"\r").expect("Enter opens the menu");
    wait_tall(&captured, &["╓ api ", "1 view output"]);

    // UP, THE FIELD DIMS: the delta since rest speaks the dim face's
    // SGR — and its LAST emission lands after the strip's word (the
    // frame paints top rows first): the footer row's own cells are
    // among the dimmed.
    let risen = captured.lock().expect("the capture").clone();
    let delta = String::from_utf8_lossy(&risen[rest..]).into_owned();
    let dim_sgr = "38;2;98;114;164";
    assert!(
        delta.contains(dim_sgr),
        "the dim voice rides the menu's frames: {delta:?}"
    );
    assert!(
        delta.rfind(dim_sgr).expect("the dim spoke")
            > delta.rfind("dashboard").expect("the strip spoke"),
        "the dim reaches past the strip — the footer row's cells dim: {delta:?}"
    );

    // ESC: THE FIELD BRIGHTENS — the post-close repaint speaks the
    // footer's own bytes again, and the dim voice is gone from its
    // speech (nothing of the field survives the close).
    let before_esc = captured.lock().expect("the capture").len();
    writer.write_all(b"\x1b").expect("Esc closes the menu");
    wait_tall_gone(&captured, "1 view output");
    std::thread::sleep(Duration::from_millis(300));
    let settled = captured.lock().expect("the capture").clone();
    let bright = String::from_utf8_lossy(&settled[before_esc..]).into_owned();
    assert!(
        bright.contains("quit"),
        "the footer speaks again: {bright:?}"
    );
    assert!(
        !bright.contains(dim_sgr),
        "the dim voice left the field: {bright:?}"
    );

    // The farewell.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
