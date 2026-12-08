//! The aimed pane's keys: the preset picker's space toggle, the
//! adaptive pin, the live log modal, the diary scroll and the `g`
//! return, the wheel's history walk — and the arrows' catalog ring
//! cycle.

use std::io::Write as _;
use std::time::Duration;

use crate::common::*;
use crate::helpers::*;

/// The read-only monitor. A daemon with two configured
/// processes, none started — the window opens on the chosen process's
/// idle strip (first of the server's sorted list) with the fan-out
/// proven by the ring: ONE subscription per configured process, opened
/// before the alt screen. Then the harness plays operator and pins the
/// chosen process from OUTSIDE the window — and the strip flips alive,
/// the pid lands, and the child's output rides the already-warm
/// subscription into the pane. No reconnect, no re-subscribe: that is
/// the whole point of fanning out at startup. `q` closes; the daemon's
/// own rest reaps the child.
#[test]
fn the_monitor_names_the_chosen_process_and_follows_it_alive() {
    let dir = temp_dir("monitor");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);

    // Startup: the fan-out in the ring (its diary waits behind `L`
    // now — the strip's presence already implies the subscriptions,
    // which the monitor raises before the first frame), the chosen
    // strip IDLE (the lazy law — nothing runs until a verb), the
    // footer's always set.
    wait_until(&captured, &["api · idle", "q quit"]);

    // The operator pins from outside the window — the CLI rides the
    // same discovery story (cwd's ./necroproc.yaml).
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "api"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );

    // The strip flips alive (the lifecycle stream + re-sync), the pid
    // lands, and the child's opening output reaches the pane through
    // the subscription that predates its existence. And the horde
    // panel speaks the world: one alive (the pin), one idle
    // (the web that never woke) — the green bucket's E2E proof.
    wait_until(&captured, &["api * · alive", "pid ", "api-ready"]);
    let panel = screen_text(&captured);
    assert!(
        panel
            .lines()
            .any(|line| line.starts_with("    ● 1 alive · ○ 1 idle")),
        "the horde panel counts the world, indented to the titles' column: {panel:?}"
    );

    master
        .take_writer()
        .expect("take the pty writer")
        .write_all(b"q")
        .expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The picker remap: `space` opens the preset picker and its
/// second press closes it (the modal law), the panel rule advertises the
/// adaptive map — the idle process's verbs only: `p pin` names the
/// toggle's current action and `r restart` hides (the daemon would 409
/// a never-summoned process) — never a retired key (`S pin`/`u unpin`
/// are gone), and `p` — the pin/unpin verb now — is SWALLOWED while the
/// modal is up: it neither closes the picker nor leaks a pin. The
/// swallow rides a composite proof: after the swallowed `p`, the next
/// `space` must CLOSE and the one after that must RE-OPEN — so the
/// reopen gate below only passes if `p` left the modal exactly as it
/// found it. A `p` that still closed (the old toggle wiring) or one
/// that pinned through starves it, and a leaked pin fails the absence.
#[test]
fn the_space_key_toggles_the_preset_picker_and_p_waits_behind_it() {
    let dir = temp_dir("space-toggle");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);

    // Startup: the chosen strip IDLE (the lazy law) — and the chrome
    // speaking the adaptive map: the FOOTER holds the global chrome
    // (`q quit · tab procs · z freeze · L logs` —
    // the batch rite waits on a census), and the PANEL rule carries
    // the chosen's own verbs at its left slot: `p pin` naming the
    // toggle's current action, `r restart` hidden (the daemon would
    // 409 a handle-less verb), and no retired key advertised anywhere.
    wait_until(&captured, &["api · idle", "q quit"]);
    let screen = screen_text(&captured);
    let footer = screen.lines().last().unwrap_or_default().trim().to_owned();
    assert_eq!(
        footer, "q quit · tab procs · z freeze · L logs · s shutdown · c rescan · g category",
        "the idle footer speaks the global chrome: {footer:?}"
    );
    let rule = screen.lines().nth_back(1).unwrap_or_default();
    assert!(
        rule.contains("space presets · p pin") && rule.contains("live tail"),
        "the idle panel offers the pin beside the scroll word: {rule:?}"
    );
    assert!(
        !rule.contains("r restart"),
        "the restart hint hides where the daemon would refuse: {rule:?}"
    );
    assert!(
        !screen.contains("S pin") && !screen.contains("u unpin"),
        "the chrome never advertises a dead key: {screen:?}"
    );

    let mut writer = master.take_writer().expect("take the pty writer");

    // `space` opens the picker over the idle window; the title names
    // the chosen process.
    writer.write_all(b" ").expect("type space into the window");
    wait_until(&captured, &["presets · api"]);

    // The swallowed `p`, then the toggle law's composite: close,
    // re-open — the gate only passes if the modal survived the `p`.
    writer.write_all(b"p").expect("type p into the modal");
    writer.write_all(b" ").expect("type space to close");
    writer.write_all(b" ").expect("type space to re-open");
    wait_until(&captured, &["presets · api"]);
    let screen = screen_text(&captured);
    assert!(
        // The panel rule's verb slot hides whole under the glass —
        // the keys it names answer the modal, not the pane (the
        // scroll word keeps its slot; the footer's lone toggle leg
        // speaks the picker's key).
        !screen
            .lines()
            .nth_back(1)
            .unwrap_or_default()
            .contains("p pin"),
        "the modal hides the pane's verbs: {screen:?}"
    );
    assert!(
        // THE LEAK-PROOF, on the wire: the swallowed `p` never fired
        // — the daemon still holds api unpinned.
        !processes_json(&socket)["processes"]
            .as_array()
            .expect("processes array")
            .iter()
            .any(|row| row["name"] == "api" && row["pinned"] == true),
        "the swallowed `p` never leaked a pin: {screen:?}"
    );

    // The toggle closes its own modal; `q` behind it quits.
    writer.write_all(b" ").expect("type space to close");
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The verb remap: `p` is ONE state-adaptive pin/unpin toggle
/// through the real daemon — unpinned pins (the default-pin preset:
/// the daemon summons, the strip grows the `preset default` fact, the
/// child rides the subscription that predates it), pinned unpins (the
/// pin-ref releases, the daemon's stop lands, the strip reads
/// `stopped` and the death banner rides the pane). The
/// chrome rides the daemon through BOTH transitions: the idle
/// unpinned panel offers `p pin` and hides `r restart`, the pinned
/// alive panel names `p unpin` and offers the restart, and the stopped
/// panel is back to `p pin` — the verb would refuse a process whose
/// handle went with its pin. The retired keys stay dead at BOTH
/// states: `S` never pins an unpinned process, `u` never unpins —
/// pinned or unpinned — and never speaks the old refusal note.
#[test]
fn the_p_key_toggles_the_pin_state_adaptively_and_the_retired_keys_stay_dead() {
    let dir = temp_dir("pin-toggle");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);

    // Startup: the chosen strip ALIVE and UNPINNED (the birth law) —
    // the footer offers the toggle as `p pin` and the restart (the
    // Startup: the chosen strip IDLE (the lazy law) — unpinned, no
    // preset fact. The footer offers the toggle as `p pin` and hides
    // the restart (an idle process has no handle to bounce).
    wait_until(&captured, &["api · idle", "q quit"]);
    let mut writer = master.take_writer().expect("take the pty writer");

    // `S` on the idle process: retired, dead — and the strip stays
    // bare (no preset fact to vouch for).
    writer.write_all(b"S").expect("type the retired S");
    std::thread::sleep(Duration::from_millis(500));
    let screen = screen_text(&captured);
    assert!(
        screen.contains("api · idle") && !screen.contains("· preset default"),
        "the retired `S` never pinned: {screen:?}"
    );

    // `u` on the idle process: dead — and quiet about it. The old
    // wiring refused into a footer note that REPLACED the controls
    // line; the adaptive chrome standing intact is the proof.
    writer.write_all(b"u").expect("type the retired u");
    std::thread::sleep(Duration::from_millis(500));
    let screen = screen_text(&captured);
    let footer = screen.lines().last().unwrap_or_default().trim().to_owned();
    assert_eq!(
        footer, "q quit · tab procs · z freeze · L logs · s shutdown · c rescan · g category",
        "the retired `u` never refused nor unpinned — controls standing: {footer:?}"
    );

    // `p` on the idle process: the pin leg, BY ITS CONFIRM — the
    // glass asks after the process, the walk up plus Enter fires the
    // WALK (the streamed dialog rises); Esc retires it (the footer
    // assertions below read around it, and the unpin leg needs the
    // keyboard back).
    writer.write_all(b"p").expect("type p into the window");
    wait_until(&captured, &["pin \"api\"?", "> cancel"]);
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").expect("type enter into the window");
    wait_line(&captured, "pin · api");
    writer.write_all(b"\x1b").expect("tap escape");
    // The Esc retires the progress dialog — the footer's truth
    // returns with the glass's departure (the read below waits for
    // it: the glass blanks the footer while it owns the keys).
    wait_until_gone(&captured, "pin · api");
    wait_until(
        &captured,
        &["api * · alive", "· preset default", "api-ready"],
    );

    // The chrome follows the daemon: the FOOTER keeps the global
    // chrome (the batch rite waits on a census), and the PANEL rule
    // names the pinned toggle — `p unpin` — with the live process's
    // restart hint landing beside it (the verb works on the alive
    // process it just summoned).
    let screen = screen_text(&captured);
    let footer = screen.lines().last().unwrap_or_default().trim().to_owned();
    assert_eq!(
        footer, "q quit · tab procs · z freeze · L logs · s shutdown · c rescan · g category",
        "the footer speaks the global chrome: {footer:?}"
    );
    let rule = screen.lines().nth_back(1).unwrap_or_default();
    assert!(
        rule.contains("space presets · p unpin · r restart"),
        "the pinned alive panel offers the unpin and the restart: {rule:?}"
    );

    // `u` on the PINNED process: retired, dead. The uptime's
    // one-second beat gates real frames — `up 5s` leaves the wired-`u`
    // window (the unpin would have landed and stopped the child
    // seconds before) riding in the same decode the absence reads.
    writer.write_all(b"u").expect("type the retired u");
    wait_until(&captured, &["up 5s"]);
    let screen = screen_text(&captured);
    assert!(
        screen.contains("api * · alive") && screen.contains("· preset default"),
        "the retired `u` never unpinned a pinned process: {screen:?}"
    );
    assert!(
        !screen.contains("stopped"),
        "the child still lives under its pin: {screen:?}"
    );

    // `p` on the pinned process: the unpin leg, BY ITS CONFIRM — the
    // glass names the reversed toggle, the walk up plus Enter fires
    // the release. The pin-ref releases, nothing else holds it, the
    // daemon's stop lands — the strip reads `stopped`, the death
    // banner rides the pane, and the strip's preset fact drops (the
    // separator-names needle — the log pane's own `api pinned (preset
    // default)` line stays and must not count).
    writer.write_all(b"p").expect("type p into the window");
    wait_until(&captured, &["unpin \"api\"?", "> cancel"]);
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").expect("type enter into the window");
    wait_until(&captured, &["api · stopped", "stopped #1 (unpin)"]);
    // The Esc retires the walk's dialog — the footer's truth returns
    // with the glass's departure (the read below waits for it).
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until_gone(&captured, "pin · api");
    let screen = screen_text(&captured);
    assert!(
        !screen.contains("· preset default"),
        "the unpin dropped the strip's preset fact: {screen:?}"
    );

    // The chrome follows the daemon down too: the stopped process's
    // handle went with its pin, so the restart hint hides again and
    // the panel's toggle names the pin it would apply now — the
    // footer unchanged in its global chrome.
    let footer = screen.lines().last().unwrap_or_default().trim().to_owned();
    assert_eq!(
        footer, "q quit · tab procs · z freeze · L logs · s shutdown · c rescan · g category",
        "the stopped footer keeps the global chrome: {footer:?}"
    );
    let rule = screen.lines().nth_back(1).unwrap_or_default();
    assert!(
        rule.contains("space presets · p pin") && !rule.contains("r restart"),
        "the stopped panel is back to the pin offer: {rule:?}"
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The logging dialog: `L` opens the ring's tail as a NEAR-FULL
/// centered LIVE overlay — the fixed pane retired, so the bare screen
/// carries no diary at all until the key. The modal is the ring's only
/// render site, so lines that land while it is UP appear without a
/// reopen: the proof rides a `p` pin started right before the `L` —
/// the daemon's summon walk outlasts the keystroke, so `pinned
/// (preset …)` must surface in the open glass. The footer tells the
/// truth under the glass — its own `L logs` leg, the chrome's other
/// words gone. The toggle law holds:
/// the second `L` closes, Esc closes, `q` is swallowed while it is up
/// and quits only behind the close — and the world keeps spinning: the
/// strip's alive facts ride the same pin while the glass is up.
#[test]
fn the_d_key_opens_the_live_log_modal_and_toggles_it_shut() {
    let dir = temp_dir("log-modal");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "api");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);

    // The bare window: monitor pane + footer, NO diary anywhere — the
    // fixed pane retired.
    wait_until(&captured, &["api * · alive", "q quit"]);
    let bare = screen_text(&captured);
    assert!(
        !bare.contains("logging (capacity"),
        "the bare screen carries no diary: {bare:?}"
    );

    let mut writer = master.take_writer().expect("take the pty writer");

    // The pin over the RUNNING attempt is a pure REGISTRATION (the
    // birth law raised api at boot) — no daemon walk, no dialog. BY
    // ITS CONFIRM first: the glass names the unpin, the walk up plus
    // Enter fires it — THE WIRE carries the proof (the daemon holds
    // api unpinned; the rule's own `p unpin` word no longer rides
    // this window — under a glass the pane's verbs hide, and by the
    // time the glass leaves the flip has landed). `L` opens the glass
    // right behind it.
    writer.write_all(b"p").expect("type p into the window");
    wait_until(&captured, &["unpin \"api\"?", "> cancel"]);
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").expect("type enter into the window");
    wait_process(&socket, "api", |row| row["pinned"] == false);
    writer.write_all(b"L").expect("type L into the window");
    wait_until(&captured, &[" logging (capacity ", "the logging window"]);

    // THE FOOTER'S TRUTH UNDER THE GLASS: the diary is toggleable, so
    // the footer keeps its own closing key's leg — `L logs` alone,
    // the chrome's other words gone while the glass owns the keys.
    let under = screen_text(&captured);
    let footer = under.lines().last().unwrap_or_default().trim();
    assert_eq!(
        footer, "L logs",
        "the diary's leg is the footer's whole truth: {under:?}"
    );

    // A modal owns the keyboard: `q` waits behind the close — the
    // window must neither quit nor drop the glass.
    writer.write_all(b"q").expect("type q into the modal");
    std::thread::sleep(Duration::from_millis(300));
    let swallowed = screen_text(&captured);
    assert!(
        swallowed.contains(" logging (capacity "),
        "the modal swallows q — it stays up: {swallowed:?}"
    );
    assert!(
        child.try_wait().expect("probe the window").is_none(),
        "the window must not quit behind a modal"
    );

    // The picker's toggle is swallowed too: `space` must not close the
    // diary — the diary is not the picker, and a modal owns the
    // keyboard.
    writer.write_all(b" ").expect("type space into the modal");
    std::thread::sleep(Duration::from_millis(150));
    let space_kept = screen_text(&captured);
    assert!(
        space_kept.contains(" logging (capacity "),
        "space is swallowed while the diary is up: {space_kept:?}"
    );

    // The toggle closes its own modal: the diary leaves the glass.
    // And the strip — under the glass until now — speaks the pin's
    // settle: the walk landed while the glass was up.
    writer.write_all(b"L").expect("type L to close the diary");
    std::thread::sleep(Duration::from_millis(150));
    let closed = screen_text(&captured);
    assert!(
        !closed.contains("logging (capacity"),
        "the second d closed the diary: {closed:?}"
    );
    assert!(
        closed.contains("api · stopped"),
        "the strip rode the same lifecycle, revealed: {closed:?}"
    );

    // Esc closes too: `L` opens, Esc shuts.
    writer.write_all(b"L").expect("type L to reopen the diary");
    wait_until(&captured, &[" logging (capacity "]);
    writer.write_all(b"\x1b").expect("type Esc into the window");
    std::thread::sleep(Duration::from_millis(150));
    let esc_closed = screen_text(&captured);
    assert!(
        !esc_closed.contains("logging (capacity"),
        "Esc closed the diary: {esc_closed:?}"
    );

    // `q` behind the close quits clean.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The diary's scrollback: the log modal's seat is END-ANCHORED
/// — scrolling up detaches the window from the live tail and the
/// content HOLDS while new lines land (the pin), `G` releases it and
/// the tail returns, the wheel is the diary's while the glass is up,
/// and the title names the distance from home (`· ↑N`). The overflow
/// gate makes the arithmetic self-verifying: the test may not detach
/// until the OLDEST diary line (`the daemon answers …`) has fallen
/// out of the live glass, because with fewer rows than the glass
/// there is nothing to scroll. The detached proof rides a pin of the
/// OTHER process (`web` — its `turned` lines are text-distinct from
/// `api`'s): while the window sits on `api`'s oldest rows, `web`'s
/// summon walk must NOT push in; `G` must surface it.
#[test]
fn the_diary_scrolls_back_and_g_returns_to_the_live_tail() {
    let dir = temp_dir("diary-scroll");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // DEBUG capture: every lifecycle transition speaks a `turned` line
    // into the ring — the scroll testbed's content.
    pin_alive(&dir, &socket, "api");
    pin_alive(&dir, &socket, "web");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(
        &dir,
        &["--process", "api"],
        &[("RUST_LOG", "necroproc=debug")],
    );

    wait_until(&captured, &["api * · alive", "q quit"]);
    // The birth law raised web too: REGISTER its pin now so the walk
    // pinned to the other process below is the unpin's real kill walk.
    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_modal(&mut writer, &captured);

    // External control verbs (the window logs nothing for them but the
    // transitions): each half-cycle is gated on the DAEMON'S OWN truth
    // (the wire snapshot — the strip is under the glass since the horde row's
    // horde row, and diary lines are cumulative, so neither can gate a
    // cycle) plus the glass surfacing the DEBUG `turned` line, which
    // proves the render path per cycle. Each cycle fattens the diary
    // by four ONE-row `turned` lines (rising/alive/stopping/stopped —
    // the compact prefix leaves them whole), so three cycles on top of
    // the eleven startup rows clear the glass's nineteen.
    let verb = |verb: &str, name: &str| {
        std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
            .args([verb, name])
            .current_dir(&dir)
            .env_clear()
            .env("HOME", &dir)
            .env("PATH", "/usr/bin:/bin")
            .output()
            .expect("run the control verb")
    };
    // The birth law raised web too: REGISTER its pin now so the walk
    // pinned to the other process below is the unpin's real kill walk.
    let arm_web = verb("pin", "web");
    assert!(
        arm_web.status.success(),
        "the web pin registers: {}",
        String::from_utf8_lossy(&arm_web.stderr)
    );
    for cycle in 0..3 {
        let pin = verb("pin", "api");
        assert!(
            pin.status.success(),
            "the pin verb succeeds: {}",
            String::from_utf8_lossy(&pin.stderr)
        );
        wait_process(&socket, "api", |row| row["state"] == "alive");
        // CYCLE 1's pin is a pure REGISTRATION (api rose at boot — the
        // birth law; no transition, and the boot's `turned alive` line
        // predates the TUI's ring). Cycles 2-3 raise fresh from
        // banished — their `turned alive` lines are new ring content.
        if cycle > 0 {
            wait_until(&captured, &["turned alive"]);
        }
        let unpin = verb("unpin", "api");
        assert!(
            unpin.status.success(),
            "the unpin verb succeeds: {}",
            String::from_utf8_lossy(&unpin.stderr)
        );
        wait_process(&socket, "api", |row| row["state"] == "banished");
        wait_until(&captured, &["turned stopped"]);
    }

    // The overflow gate: the oldest line has fallen out of the LIVE
    // glass — the diary now holds more rows than the window shows.
    wait_until_gone(&captured, "the daemon answers ");

    // To the top: pages clamp at the oldest retained row, and the
    // title names the retained depth.
    for _ in 0..5 {
        writer
            .write_all(b"\x1b[5~")
            .expect("type PageUp into the modal");
        std::thread::sleep(Duration::from_millis(40));
    }
    wait_until(&captured, &["the daemon answers ", "· ↑"]);

    // THE UNPIN: a kill walk on the other process lands in the ring
    // BELOW the detached window — the oldest line holds its seat and
    // the new lines do not push in. The strip cannot vouch for `web`
    // (it is not the chosen process), so the verb's own success plus
    // a breath stands in for the landing; the proof completes after
    // `G`, where the waited-for line retroactively dates the landing.
    let unpin_web = verb("unpin", "web");
    assert!(
        unpin_web.status.success(),
        "the web unpin succeeds: {}",
        String::from_utf8_lossy(&unpin_web.stderr)
    );
    std::thread::sleep(Duration::from_millis(500));
    let held = screen_text(&captured);
    assert!(
        held.contains("the daemon answers "),
        "the window's content stood still: {held:?}"
    );
    assert!(
        !held.contains("web turned stopping"),
        "the landing did not push into the glass: {held:?}"
    );

    // `G` releases the seat: the tail returns and `web`'s walk
    // surfaces without a reopen.
    writer.write_all(b"G").expect("type G into the modal");
    wait_until(&captured, &["web turned stopped"]);
    let live_again = screen_text(&captured);
    assert!(
        !live_again.contains("· ↑"),
        "the released seat wears no marker: {live_again:?}"
    );

    // The wheel is the diary's while the glass is up: two up-notches
    // = six rows out, the title says so; two down-notches return to
    // the live tail and the marker leaves with the seat.
    wheel(&mut writer, 2, true);
    wait_until(&captured, &["· ↑6"]);
    wheel(&mut writer, 2, false);
    wait_until_gone(&captured, "· ↑");

    // The toggle still closes its own modal; `q` behind the close
    // quits clean.
    writer.write_all(b"L").expect("type L to close the diary");
    std::thread::sleep(Duration::from_millis(150));
    let closed = screen_text(&captured);
    assert!(
        !closed.contains("logging (capacity"),
        "the second d closed the diary: {closed:?}"
    );
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE WHEEL: the mouse wheel is the monitor pane's
/// scrollback control. The monk chants thirty verses — more than the
/// daemon's 24-row viewport holds — and sleeps, so the parser holds
/// history the pane cannot show. Up-notches walk the pane back through
/// it (part-way first, then to the spawn separator at the very
/// top), and down-notches return the live tail; the raw `?1000h`
/// proves the window took the wheel over from the terminal for its
/// lifetime.
///
/// The arithmetic this test rides: the separator plus thirty CRLF
/// verses is 31 content rows plus the cursor's empty resting row — 32
/// on a 24-row viewport — so eight rows of history sit above the live
/// window (separator + verses 10..16) and the 21-row pane (the
/// fixed pane's ten rows went to the body), anchored at the cursor's
/// bottom, opens on verses 20..39. A scrolled pane seats at the
/// window's TOP, so the partial scroll still tops on `verse 11` and
/// the full clamp still opens on the separator.
#[test]
fn the_wheel_scrolls_the_pane_back_through_the_history() {
    let dir = temp_dir("wheel");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_monk(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // THE PIN raises monk before the window: the pane's verses flow
    // from the opening frame.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "{}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_process(&socket, "monk", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "monk"], &[]);

    // Startup: the chosen strip ALIVE — the chant already running (the
    // fan-out's diary lines wait behind `L`; the strip's presence
    // implies the subscriptions). The strip rides the composed top
    // rule — one row BELOW the horde panel — and the bottom rule
    // speaks the live tail.
    wait_until(&captured, &["monk * · alive", "q quit", "live tail"]);
    let screen = screen_text(&captured);
    let rows = screen.lines().collect::<Vec<_>>();
    assert_eq!(rows.len(), 24, "the decode is the full screen");
    assert!(
        rows[0].starts_with(" [1] dashboard · [2] monitor: monk"),
        "the tab strip rules the first row: {:?}",
        rows[0]
    );
    assert_eq!(
        rows[1].trim_end(),
        "    ● 1 alive",
        "the horde panel names the world, indented to the titles' column: {:?}",
        rows[1]
    );
    assert!(
        rows[2].starts_with("─══ monk * · alive"),
        "the strip hugs the top rule's LEFT edge: {:?}",
        rows[2]
    );
    assert!(
        rows[22].trim_end().ends_with("══ live tail ══─"),
        "the scroll state hugs the bottom rule's RIGHT edge: {:?}",
        rows[22]
    );

    // The operator summons from outside the window (the monitor test's
    // pin): thirty verses ride the already-warm subscription into the
    // parser, and the pane opens on the live tail — verses 30..39 with
    // the cursor's empty resting row at its bottom.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_until(&captured, &["monk * · alive", "verse 39"]);
    // The verse stream ENDS at 39 (the child sleeps after the seq) —
    // wait it out so the scroll math is deterministic against a fixed
    // history.
    std::thread::sleep(Duration::from_millis(800));

    // The wheel capture is a raw-byte fact, not a screen cell.
    assert!(
        String::from_utf8_lossy(
            &captured
                .lock()
                .expect("the capture lock cannot be poisoned")
        )
        .contains("\u{1b}[?1000h"),
        "the window must take over the mouse wheel"
    );

    // Two up-notches, six rows — a PARTIAL scroll, no clamp: the pane
    // tops on `verse 15` and the tail has left it, and the bottom rule
    // names the walk (the scroll state IS the bottom rule). The
    // geometry is the seat's: the child summoned into the holder's 20×80
    // world (the boot takeover post), so the screen holds verses
    // 21..39 and the seat walks the scrollback's tail.
    let mut writer = master.take_writer().expect("take the pty writer");
    wheel(&mut writer, 2, true);
    wait_until(&captured, &["history ↑ 6"]);
    assert!(
        !screen_text(&captured).contains("verse 39"),
        "the tail left the pane while scrolled back: {:?}",
        screen_text(&captured)
    );

    // Two more demand the full twelve and clamp there. The rule names
    // the clamp (the top row's content rides the separator count —
    // under the birth law the resize edge precedes the spawn in the
    // history, so the clamp's top row is a verse, not the spawn line).
    wheel(&mut writer, 2, true);
    wait_until(&captured, &["history ↑ 12"]);

    // Four down-notches travel the full twelve the other way: past the
    // clamp, back to the live tail — the history leaves, the newest
    // verses return, and the rule returns to its rest.
    wheel(&mut writer, 4, false);
    wait_until(&captured, &["verse 30", "verse 39", "live tail"]);
    assert!(
        !screen_text(&captured).contains("verse 10"),
        "the history left the pane at the tail: {:?}",
        screen_text(&captured)
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE ARROWS CYCLE THE MONITOR: `Left`/`Right` walk the chosen pane
/// through the catalog's world order — WRAPPING both ends — and the
/// switch rides the dropdown's own `switch_to` path, so the pane
/// re-points (the old body dissolves) and the strip's label follows.
/// The banner needles prove each seat: two processes, both pinned
/// alive from OUTSIDE the window, each pane speaking its own ready
/// line and nothing of its neighbor's. The footer stays quiet about
/// the walk (the surplus key, unadvertised like every other).
#[test]
fn the_arrows_cycle_the_chosen_pane_through_the_catalog() {
    let dir = temp_dir("cycle");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n\
             \x20 - name: api\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo api-ready; sleep 30\"]\n\
             \x20 - name: postgres\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo pg-ready; sleep 30\"]\n",
            socket.display()
        ),
    )
    .expect("write the two-banner config");
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: both pinned alive from
    // OUTSIDE, each parser warm with its own banner — the ring walk
    // below re-points between warm panes, never waiting on a raise.
    for name in ["api", "postgres"] {
        let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
            .args(["pin", name])
            .current_dir(&dir)
            .env_clear()
            .env("HOME", &dir)
            .env("PATH", "/usr/bin:/bin")
            .output()
            .expect("run the pin verb");
        assert!(
            pin.status.success(),
            "the pin verb succeeds: {}",
            String::from_utf8_lossy(&pin.stderr)
        );
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);
    wait_until(&captured, &["api * · alive", "api-ready"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // RIGHT — the neighbor: postgres's strip label, its banner riding
    // the warm parser, and api's body DISSOLVED (a switch is a
    // re-render from another parser, not a re-subscribe).
    writer
        .write_all(b"\x1b[C")
        .expect("type right into the window");
    wait_until(&captured, &["postgres * · alive", "pg-ready"]);
    wait_until_gone(&captured, "api-ready");

    // RIGHT again — off the last WRAPS to the first: api's seat
    // returns whole (label, banner, pin fact).
    writer
        .write_all(b"\x1b[C")
        .expect("type right into the window");
    wait_until(&captured, &["api * · alive", "api-ready"]);
    wait_until_gone(&captured, "pg-ready");

    // LEFT — backward off the first WRAPS to the last: postgres
    // again.
    writer
        .write_all(b"\x1b[D")
        .expect("type left into the window");
    wait_until(&captured, &["postgres * · alive", "pg-ready"]);
    wait_until_gone(&captured, "api-ready");

    // LEFT again — the plain backward step lands home on api, and
    // the walk never advertised itself: the footer keeps its base
    // row (the arrows are the surplus key, unadvertised like the
    // wheel).
    writer
        .write_all(b"\x1b[D")
        .expect("type left into the window");
    wait_until(&captured, &["api * · alive", "api-ready"]);
    wait_until_gone(&captured, "pg-ready");
    let footer = screen_text(&captured)
        .lines()
        .last()
        .unwrap_or_default()
        .trim()
        .to_owned();
    assert_eq!(
        footer, "q quit · tab procs · z freeze · L logs · s shutdown · c rescan · g category",
        "the arrows stay unadvertised: {footer:?}"
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
