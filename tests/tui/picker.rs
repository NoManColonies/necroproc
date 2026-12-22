//! The picker's verbs: the chosen preset pinned, the keys pinning
//! and unpinning, the `r` key bouncing, reviving, and walking an
//! unchosen corpse with its refusal.

use std::io::Write as _;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// The remap, whole: the picker (`space`, a toggle) and the
/// state-adaptive `p` (pin when unpinned, unpin when pinned). Choosing
/// a preset in the picker issues `POST /pin {names, preset}` — the pin
/// API IS the preset-selection API — so the monitored process
/// summons with THE chosen preset's instruction; `p` on the pinned
/// process releases the pin (the unpin latch: nothing else holds it, so
/// it stops); `p` on the unpinned process pins the default-pin preset
/// again. A refusal — `r` on a never-summoned process, the map's one
/// reachable refusal — speaks in the footer (the themed error) until
/// the next keypress acknowledges it.
#[test]
fn the_picker_pins_the_chosen_preset_and_the_keys_pin_and_unpin() {
    let dir = temp_dir("picker");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_choir(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "choir"], &[]);

    wait_until(&captured, &["choir · idle"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // `r` on the never-summoned choir: BY ITS CONFIRM — the glass
    // asks after the process, the walk up plus Enter fires the wire,
    // the daemon refuses (no handle, nothing to restart) and the
    // refusal SPEAKS in the footer, in red — the streamed walk's
    // verdict verbatim (the failure frame's reason, no route or
    // status prose around it). The strip is untouched. The
    // footer-specific proof matters: the ring's WARN line below
    // carries the same words forever, so the needle alone could pass
    // on the ring's copy — `wait_footer` reads only the decode's LAST
    // row. The note is a carousel: the prose is long against a
    // 78-cell window, so it WALKS — the head fragment rides the whole
    // first cycle (phase-robust, never an exact offset), and the
    // TAIL — clamped away in the old static world — surfaces when the
    // walk reaches the end.
    writer.write_all(b"r").expect("type r into the window");
    wait_until(&captured, &["restart \"choir\"?", "> cancel"]);
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").expect("type enter into the window");
    wait_footer(&captured, "choir has never been started —");
    // The walk's proof: the tail the row once lost now has its day.
    wait_footer(&captured, "pin it first");

    // `space` opens the picker — and the keypress acknowledges the
    // note (the controls are back in the footer). No active preset yet
    // (the choir is unselected), so the cursor opens on the first,
    // `chant`. THE FOOTER'S TRUTH UNDER THE GLASS: the picker is
    // toggleable, so the footer keeps its own closing key's leg —
    // `space presets` alone, the chrome's other words gone while the
    // glass owns the keys.
    writer.write_all(b" ").expect("type space into the window");
    wait_until(&captured, &["presets · choir", "space presets"]);
    let modal = screen_text(&captured);
    // The acknowledgement is a footer fact: the ring's WARN copy keeps
    // the refusal's words forever (that is its job), so the last row —
    // the footer's — is where the controls must be back (the picker's
    // own leg, the only word left).
    let footer = footer_text(&captured);
    assert_eq!(
        footer, "space presets",
        "the keypress acknowledged the refusal — the picker's leg stands: {modal:?}"
    );
    assert!(
        modal.contains("chant") && modal.contains("hum"),
        "the catalog lists both presets: {modal:?}"
    );

    // `space` TOGGLES: the second press closes its own modal (the
    // footer's controls are back, the list is gone); the third reopens
    // it for the actual choosing.
    writer
        .write_all(b" ")
        .expect("second space closes the picker");
    std::thread::sleep(Duration::from_millis(100));
    let closed = screen_text(&captured);
    assert!(
        !closed.contains("presets · choir"),
        "the second space closed the picker: {closed:?}"
    );
    writer
        .write_all(b" ")
        .expect("third space reopens the picker");
    wait_until(&captured, &["presets · choir"]);

    // THE PICKER SPEAKS MOUSE: a press on the first row (`chant`) —
    // the pin fires its streamed walk (the dialog its loud face),
    // the glass closing behind the choice.
    let title_row = line_row_of(&captured, "presets · choir");
    click_at(&mut writer, 40, title_row + 1);
    wait_line(&captured, "pin · choir");
    // THE OUTSIDE CLICK RETIRES THE DIALOG — the global rule's
    // loudest face: the walk concluded (the receipt slept through),
    // and a press off the glass is Esc's twin, closing it aborting
    // nothing.
    wait_process(&socket, "choir", |row| row["state"] == "alive");
    std::thread::sleep(Duration::from_millis(200));
    click_at(&mut writer, 1, 1);
    wait_until_gone(&captured, "pin · choir");
    wait_until(&captured, &["choir * · alive", "· [chant]"]);

    // The OUTSIDE press dismisses the reopened picker (the chooser
    // law), and one more `space` brings it back for the keys' leg.
    writer.write_all(b" ").expect("space reopens the picker");
    wait_until(&captured, &["presets · choir"]);
    click_at(&mut writer, 1, 1);
    wait_until_gone(&captured, "presets · choir");
    writer
        .write_all(b" ")
        .expect("space reopens the picker again");
    wait_until(&captured, &["presets · choir"]);

    // Down to `hum`, Enter: the pin RESOLVES to the chosen preset —
    // the choir summons with hum's instruction, and its opening line
    // rides the warm subscription into the pane. The streamed walk
    // rises the dialog first; Esc retires it (aborts nothing — the
    // needles are the walk's own conclusion).
    writer.write_all(b"\x1b[B").expect("arrow down to hum");
    writer.write_all(b"\r").expect("Enter on hum");
    wait_line(&captured, "pin · choir");
    // THE WALK'S CONCLUSION, on the wire, BEFORE the retire: the
    // receipt event rides a beat behind the state flip, and an Esc
    // that beats it sees the receipt RE-RISE the dialog (the late
    // `p` below would land in the still-open modal).
    wait_process(&socket, "choir", |row| row["state"] == "alive");
    std::thread::sleep(Duration::from_millis(200));
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until_gone(&captured, "pin · choir");
    wait_until(&captured, &["choir * · alive", "· [hum]", "hum-begin"]);

    // `p` on the pinned choir: the unpin leg, BY ITS CONFIRM — the
    // glass names the reversed toggle, the walk up plus Enter fires
    // the release. Nothing else holds the choir, so the latch lets it
    // die — the strip speaks the banishment. The kill owned the
    // ending, and its banner lands in the pane below the hum
    // attempt's own stream — the daemon speaks the death edge even
    // for the banishment.
    writer.write_all(b"p").expect("type p into the window");
    wait_until(&captured, &["unpin \"choir\"?", "> cancel"]);
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").expect("type enter into the window");
    wait_until(&captured, &["choir · stopped"]);
    wait_until(&captured, &["stopped #2 (unpin)"]);
    let stopped = screen_text(&captured);
    // The phrase targets the BANNER (`[hum] · stopped …` — the death
    // edge speaks the preset the dying attempt ran under), not
    // any bare occurrence of the words — a summary seat above the
    // pane may legitimately speak them too.
    match (
        stopped.find("hum-begin"),
        stopped.find("[hum] · stopped #2 (unpin)"),
    ) {
        (Some(out), Some(banner)) => assert!(
            out < banner,
            "the death banner lands below the child's stream: {stopped:?}"
        ),
        _ => panic!("the pane lost its story: {stopped:?}"),
    }

    // `p` on the now-unpinned choir: the pin leg, BY ITS CONFIRM —
    // the default-pin preset (first in the list, `chant`, no modal):
    // a fresh summon speaks chant's opening line. The dialog rises
    // with the walk; Esc retires it before `q` (a modal owns the
    // keyboard — `q` waits behind it).
    writer.write_all(b"p").expect("type p into the window");
    wait_until(&captured, &["pin \"choir\"?", "> cancel"]);
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").expect("type enter into the window");
    wait_line(&captured, "pin · choir");
    // Same law: the wire's conclusion seats the receipt BEFORE the
    // Esc — nothing follows to re-rise the dialog over the `q`.
    wait_process(&socket, "choir", |row| row["state"] == "alive");
    std::thread::sleep(Duration::from_millis(200));
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until_gone(&captured, "pin · choir");
    wait_until(&captured, &["choir * · alive", "· [chant]", "chant-begin"]);

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The restart verb `r`: the corrective rite — the in-place bounce.
/// The alive attempt retires, a fresh one rises in the same handle. The
/// pane is the SERVER screen's mirror (the persistence rule: the
/// screen is never reset across attempts — the separators mark the
/// boundaries IN a continuous history), so the fresh banner lands BELOW
/// the old attempt's words, never instead of them: a client that wiped
/// its grid at the separator would desync from the snapshot replays
/// and the same-history scrollback the daemon holds. The strip speaks
/// the attempt number; the pane speaks the whole story. A modal
/// swallows the key.
#[test]
fn the_r_key_bounces_the_chosen_process() {
    let dir = temp_dir("restart");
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

    wait_until(&captured, &["api · idle"]);

    // The operator summons api from OUTSIDE the window: the FIRST
    // attempt's separator rides the warm subscription — this is also
    // the baseline the bounce must retire.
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
    wait_until(
        &captured,
        &["api * · alive", "spawn #1 (spawn)", "api-ready"],
    );

    let mut writer = master.take_writer().expect("take the pty writer");

    // A modal owns the keyboard: `r` inside the dropdown does NOTHING
    // — the modal stays up, the daemon is never asked, the strip keeps
    // its alive facts.
    writer.write_all(b"\t").expect("Tab opens the dropdown");
    wait_until(&captured, &["processes · api"]);
    writer.write_all(b"r").expect("type r into the modal");
    std::thread::sleep(Duration::from_millis(150));
    let swallowed = screen_text(&captured);
    assert!(
        swallowed.contains("processes · api"),
        "the modal swallows r — it stays up: {swallowed:?}"
    );
    assert!(
        swallowed.contains("api * · alive") && !swallowed.contains("attempt #"),
        "no restart slipped past the modal: {swallowed:?}"
    );
    writer.write_all(b"\t").expect("Tab closes the dropdown");
    std::thread::sleep(Duration::from_millis(150));
    let closed = screen_text(&captured);
    assert!(
        !closed.contains("processes · api"),
        "the toggle closed the dropdown: {closed:?}"
    );

    // THE DROPDOWN SPEAKS MOUSE: reopened, a press on web's row —
    // the second interior line below the title — seats the cursor by
    // name and fires the pane switch (the dropdown's whole Enter
    // path), the glass closing behind the choice.
    writer.write_all(b"\t").expect("Tab reopens the dropdown");
    wait_until(&captured, &["processes · api"]);
    let title_row = line_row_of(&captured, "processes · api");
    click_at(&mut writer, 40, title_row + 2);
    wait_until_gone(&captured, "processes · api");
    wait_until(&captured, &["[2] monitor: web"]);

    // Reopened, the chooser opens ON the new choice — and the
    // OUTSIDE press dismisses it (the chooser law, the click
    // consumed).
    writer.write_all(b"\t").expect("Tab reopens the dropdown");
    wait_until(&captured, &["processes · web"]);
    click_at(&mut writer, 1, 1);
    wait_until_gone(&captured, "processes · web");

    // The click back: api's row re-aims the pane (the bounce below
    // speaks over api again).
    writer.write_all(b"\t").expect("Tab reopens the dropdown");
    wait_until(&captured, &["processes · web"]);
    let title_row = line_row_of(&captured, "processes · web");
    click_at(&mut writer, 40, title_row + 1);
    wait_until_gone(&captured, "processes · web");
    wait_until(&captured, &["[2] monitor: api"]);

    // THE BOUNCE: `r` on the alive api, BY ITS CONFIRM — the glass
    // asks, the walk up plus Enter fires the wire. The old attempt
    // retires, the fresh one rises in the same handle — the strip
    // counts the attempt, the pane opens on the new separator, and
    // the FIRST attempt's words are gone in the same breath.
    writer.write_all(b"r").expect("type r into the window");
    wait_until(&captured, &["restart \"api\"?", "> cancel"]);
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").expect("type enter into the window");
    // THE DIALOG: rises at `validated` — the rite's target as a flat
    // row, the throbber riding the border while the rite runs. Esc
    // mid-walk is the whole gesture: the glass closes and aborts
    // nothing — the needles below are the walk's own conclusion,
    // reached without the dialog.
    let _title = wait_line(&captured, "restart · api");
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until_gone(&captured, "restart · api");
    wait_until(
        &captured,
        &[
            "api * · alive",
            "attempt #2",
            "spawn #2 (manual-restart)",
            "api-ready",
        ],
    );
    let bounced = screen_text(&captured);
    assert!(
        bounced.contains("spawn #1 (spawn)"),
        "the pane mirrors the server screen — attempt 1's words persist: {bounced:?}"
    );
    assert_eq!(
        bounced.matches("api-ready").count(),
        2,
        "both attempts speak in one continuous history: {bounced:?}"
    );

    // The key is repeatable, not a one-shot: the second bounce climbs
    // the counter and retires attempt 2's screen the same way. The
    // third opening line lands a beat behind its separator (the child
    // must speak), so the ECHO COUNT is the needle — a separator can
    // render while its attempt's words are still in flight. The
    // dialog rises again with the verb; Esc retires it first. THE
    // CONFIRM RIDES THE REPEAT: the glass asks every time.
    writer.write_all(b"r").expect("type r again");
    wait_until(&captured, &["restart \"api\"?", "> cancel"]);
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").expect("type enter into the window");
    wait_line(&captured, "restart · api");
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until(&captured, &["attempt #3", "spawn #3 (manual-restart)"]);
    let start = Instant::now();
    let twice = loop {
        let screen = screen_text(&captured);
        if screen.matches("api-ready").count() == 3 {
            break screen;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the third attempt's opening line never rendered — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(
        twice.contains("spawn #1 (spawn)") && twice.contains("spawn #2 (manual-restart)"),
        "three attempts, one continuous pane — nothing ever wiped: {twice:?}"
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The other half: the revive. The operator kills the child
/// OUTSIDE the window (the pid read off the strip — the wire-carried
/// facts at work), the daemon lands the corpse in Crashed, and `r`
/// revives it IN PLACE — `spawn #2 (revive)` lands in the SAME
/// continuous history, the corpse's screen intact above it: the
/// persistence rule keeps the pane the server screen's mirror.
#[test]
fn the_r_key_revives_a_crashed_process() {
    let dir = temp_dir("revive");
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

    wait_until(&captured, &["api · idle"]);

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
    wait_until(
        &captured,
        &["api * · alive", "spawn #1 (spawn)", "api-ready"],
    );

    // The pid comes off the strip — the client's own truth, carried by
    // the wire), is the handle the kill needs.
    let screen = screen_text(&captured);
    let strip = screen
        .lines()
        .find(|line| line.contains("api * · alive"))
        .expect("the alive strip names the process");
    let pid: String = strip
        .split("pid ")
        .nth(1)
        .expect("the alive strip carries the pid")
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    assert!(!pid.is_empty(), "a pid to kill: {strip:?}");
    std::process::Command::new("kill")
        .args(["-TERM", &pid])
        .output()
        .expect("signal the child");
    wait_until(&captured, &["api * · crashed"]);
    // The death poll speaks the ending into the same pane — the
    // state event lands a beat before the banner (state first, then the
    // pump drains and the banner feeds), so the banner waits its own gate.
    wait_until(&captured, &["crashed #1 (killed by signal)"]);

    // `r` on the corpse: the revive — same handle, fresh attempt, BY
    // ITS CONFIRM: the glass asks, the walk up plus Enter fires the
    // rite. The dialog rises at `validated` (the corpse its flat
    // row); Esc mid-rite retires the glass and aborts nothing — the
    // needles are the rite's own conclusion.
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"r").expect("type r into the window");
    wait_until(&captured, &["restart \"api\"?", "> cancel"]);
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").expect("type enter into the window");
    wait_line(&captured, "restart · api");
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until_gone(&captured, "restart · api");
    wait_until(
        &captured,
        &[
            "api * · alive",
            "attempt #2",
            "spawn #2 (revive)",
            "crashed #1 (killed by signal)",
            "api-ready",
        ],
    );
    let revived = screen_text(&captured);
    assert!(
        revived.contains("spawn #1 (spawn)"),
        "the corpse's screen persists — the mirror never wipes: {revived:?}"
    );
    assert_eq!(
        revived.matches("api-ready").count(),
        2,
        "corpse and revival speak in one history: {revived:?}"
    );
    // The daemon speaks BOTH edges of attempt #1 and the raise edge of
    // #2 — one continuous history, in that order. (The phrases target
    // the daemon LINES, not any bare occurrence — a summary seat above
    // the pane may legitimately speak the same words.)
    match (
        revived.find("spawn #1 (spawn)"),
        revived.find("[default] · crashed #1 (killed by signal)"),
        revived.find("spawn #2 (revive)"),
    ) {
        (Some(a), Some(b), Some(c)) => assert!(
            a < b && b < c,
            "raise, death, revive — the daemon speaks both edges, in order: {revived:?}"
        ),
        _ => panic!("the pane lost a daemon line: {revived:?}"),
    }

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The batch rite: `R` is GLOBAL — the chosen process stays
/// alive while an UNCHOSEN corpse walks — and the horde panel (the
/// topmost row) speaks the `◉ 1 crashed` bucket only while corpses
/// exist. The footer's `R revive` advertisement rides the census —
/// no corpses, no leg —
/// the verb stays mapped regardless (an unadvertised verb still walks).
/// On a healthy world the key still fires; the daemon's 409 speaks
/// in the footer (the carousel feeds on exactly this refusal).
#[test]
fn the_r_key_walks_an_unchosen_corpse_and_the_refusal_speaks() {
    let dir = temp_dir("batch-restart");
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
    wait_until(&captured, &["api · idle", "q quit"]);

    // The healthy world: no census on the top rule, no batch leg in
    // the footer.
    let healthy = screen_text(&captured);
    assert!(
        healthy.contains("api · idle"),
        "the chosen strip: {healthy:?}"
    );
    assert!(
        !healthy.contains("crashed"),
        "a healthy world spends no cells on the census: {healthy:?}"
    );
    assert!(
        !healthy.contains("R revive"),
        "no census, no batch leg: {healthy:?}"
    );

    // `R` fires anyway (mapped, just unadvertised), BY ITS CONFIRM:
    // the glass asks before the sweep, the walk up plus Enter fires
    // the wire — the daemon refuses and the footer note speaks the
    // refusal verbatim. The note is a carousel — the prose is 89
    // cells against a 78-cell window, so it WALKS: the mid fragment
    // rides the whole first cycle (phase-robust, never an exact
    // offset), and the tail the old static clamp never showed
    // surfaces at the walk's end.
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"R").expect("type R into the window");
    wait_until(&captured, &["revive every crashed process?", "> cancel"]);
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").expect("type enter into the window");
    wait_footer(&captured, "/processes/revive (409): nothing is crashed");
    wait_footer(&captured, "no walk to kick");
    // A keypress acknowledges the note away (the footer's law) — the
    // whole-cycle needle leaves with it: the walk may already have
    // scrolled the head off, so only a fragment visible at EVERY
    // phase proves the note is gone rather than merely out of seat.
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until_gone(&captured, "nothing is crashed");

    // The corpse: web pinned from OUTSIDE the window, then killed by
    // signal. The strip cannot vouch for web — it is not the chosen
    // process — so the wire snapshot gates each step.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "web"])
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
    wait_process(&socket, "web", |row| row["state"] == "alive");
    let web_pid = processes_json(&socket)["processes"]
        .as_array()
        .expect("processes array")
        .iter()
        .find(|row| row["name"] == "web")
        .expect("web on the wire")["pid"]
        .as_u64()
        .expect("alive pid");
    necroproc::util::signal::signal_group(web_pid as u32, libc::SIGKILL);
    wait_process(&socket, "web", |row| row["state"].is_object());

    // THE HORDE SUMMARY: the topmost row speaks the whole
    // world — `◉ 1 crashed · ○ 1 idle`, the glyphed buckets above
    // the title —
    // while the CHOSEN strip stays bare: the crashed report lives in
    // the panel, not on the rule. The footer's budget is full now —
    // the permanent claims (the goodbye, the stroke, the dialog)
    // took the cells.
    wait_until(&captured, &["◉ 1 crashed"]);
    let census = screen_text(&captured);
    let panel = census
        .lines()
        .find(|line| line.contains("◉ 1 crashed"))
        .expect("the horde panel renders");
    assert!(
        panel.starts_with("    ◉ 1 crashed · ○ 1 idle"),
        "the panel names every bucket, indented to the titles' column: {panel:?}"
    );
    let rule = census
        .lines()
        .find(|line| line.contains("api · idle"))
        .expect("the chosen rule renders");
    assert!(
        !rule.contains("crashed"),
        "the strip stays bare — the report lives in the panel: {rule:?}"
    );
    // The census splits the chrome: the FOOTER speaks the permanent
    // claims and the batch leg YIELDS (the full line with `R` is 85
    // cells against the 80-col row — the claims are the scarcer
    // seats; the version corner's cells ride the same budget). `R`
    // answers its key either way: an
    // unadvertised-but-mapped verb still fires (the wire below is
    // the proof).
    assert!(
        census.contains("q quit · tab procs · z freeze · ? hint · s shutdown"),
        "the footer holds the chrome — the batch leg yields: {census:?}"
    );
    let rule = census
        .lines()
        .find(|line| line.contains("p pin") && line.contains("live tail"))
        .expect("the panel rule renders");
    assert!(
        rule.contains("space presets · p pin"),
        "the chosen's verbs: {rule:?}"
    );

    // `R`: the batch walks the corpse back, BY ITS CONFIRM — the
    // glass asks over the dashboard, the walk up plus Enter fires the
    // walk — and the receipt lands in the diary, then the bucket
    // empties and the leg leaves. Only the daemon could have flipped
    // web; the window never aimed at it. The dialog rises GLOBAL like
    // the verb — the unchosen corpse is its row; Esc retires it (the
    // wire waits below are the walks' own conclusion).
    writer.write_all(b"R").expect("type R into the window");
    wait_until(&captured, &["revive every crashed process?", "> cancel"]);
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").expect("type enter into the window");
    wait_line(&captured, "batch revive · web");
    writer.write_all(b"\x1b").expect("tap escape");
    wait_process(&socket, "web", |row| row["state"] == "alive");
    wait_until_gone(&captured, "◉ 1 crashed");
    // The crashed count disappears while the revive is still in progress.
    // Wait for the terminal to render the daemon's settled state.
    wait_until(&captured, &["● 1 alive · ○ 1 idle"]);
    let settled = screen_text(&captured);
    assert!(
        settled.contains("api · idle") && !settled.contains("crashed"),
        "the world is healthy again: {settled:?}"
    );
    assert!(
        settled
            .lines()
            .any(|line| line.starts_with("    ● 1 alive · ○ 1 idle")),
        "the panel speaks the settled world, indented to the titles' column: {settled:?}"
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE HOVER BESIDE THE GLASS NEVER LIGHTS THE PICKER: the chooser's
/// glass is content-fit centered — its rows' y band spans the
/// screen's width, and a pointer resting BESIDE the glass on an
/// aligned row is not on the chooser (the column gates the glass's
/// x extent — the hover was the one arm the outside-click dismiss
/// never covered). On-glass motion wraps its row; beside-glass
/// motion on the very same row unwraps it.
#[test]
fn the_hover_beside_the_glass_never_lights_the_picker() {
    let dir = temp_dir("picker-hover");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_choir(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "choir"], &[]);
    wait_until(&captured, &["choir · idle"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // The picker up: two rows under a centered glass, the cursor on
    // `chant` (the fresh-open law).
    writer.write_all(b" ").expect("type space into the window");
    wait_until(&captured, &["presets · choir"]);

    // ON-GLASS MOTION WRAPS ITS ROW: hum's line under the pointer —
    // the wrap speaks (the positive control: the harness sends the
    // hover and the picker answers it).
    let title_row = line_row_of(&captured, "presets · choir");
    move_at(&mut writer, 40, title_row + 2);
    wait_until(&captured, &["> hum <"]);

    // BESIDE-GLASS MOTION ON THE SAME ROW UNWRAPS: column 1 shares
    // hum's screen row but sits left of the glass — the old world
    // kept the wrap lit from here. The cursor's own mark (`chant`)
    // is the proof the glass still stands through the motion.
    move_at(&mut writer, 1, title_row + 2);
    wait_until_gone(&captured, "> hum <");
    assert!(
        screen_text(&captured).contains("> chant"),
        "the glass stands through the beside-glass motion"
    );

    // The farewell rides the picker's OWN key first — the modal owns
    // the keys, `q` answers only after the toggle closes it.
    writer.write_all(b" ").expect("space closes the picker");
    wait_until_gone(&captured, "presets · choir");
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FITTING DROPDOWN: the picker's content-hugging glass
/// (rows + 2) makes every fitting catalog a fits-exact rung of the
/// settle law — and the last option ALWAYS sits within the margin of
/// the bottom edge, so the walk to it once shoved two rows off the
/// top of a glass that never needed to scroll. THE PIN: six presets,
/// the cursor walked to the last — every option still stands, the
/// FIRST on top, the whole catalog unscrolled.
#[test]
fn the_fitting_picker_walks_its_last_option_and_the_first_still_stands() {
    let dir = temp_dir("picker-fits");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_scale(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "scale"], &[]);
    wait_until(&captured, &["scale · idle"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // The picker opens on the unselected scale: the cursor on the
    // SORTED-first preset (aeolian — the rows sort, config order
    // be damned), the glass hugging all six rows.
    writer.write_all(b" ").expect("type space into the window");
    wait_until(&captured, &["presets · scale", "> aeolian"]);

    // THE WALK to the last option — five Downs, the cursor riding the
    // gutter's `>` — and the FIX's FACE: the first option still
    // stands (the old drag shoved ionian and dorian off the top,
    // blanks below). The whole catalog unscrolled, the cursor on the
    // last row.
    for _ in 0..5 {
        writer.write_all(b"\x1b[B").expect("arrow down the picker");
    }
    wait_until(&captured, &["> phrygian"]);
    let screen = screen_text(&captured);
    for row in [
        "  aeolian",
        "  dorian",
        "  ionian",
        "  locrian",
        "  lydian",
        "> phrygian",
    ] {
        assert!(
            screen.contains(row),
            "the fitting glass keeps every option standing: {screen:?}"
        );
    }

    // The farewell rides the picker's OWN key first — the modal owns
    // the keys, `q` answers only after the toggle closes it.
    writer.write_all(b" ").expect("space closes the picker");
    wait_until_gone(&captured, "presets · scale");
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DROPDOWN WHEELS THE CONTENT, THE KEYS OWN THE CURSOR: Tab
/// raises it over the grove's twenty-six rows (a capped glass
/// scrolling the overflow), and a notch scrolls the STORED window —
/// three rows, the `>` holding (it drifts OUT of the glass). The
/// first Arrow BRINGS THE ROW TO THE VIEWPORT: the cursor HOPS onto
/// the nearest in-view row (the margin's air included) and the
/// window stands where the wheel left it — no rewind to the scroll's
/// origin (the operator's catch on the old rescue). The next arrows
/// walk from the visible row. The wheel to the end clamps at the
/// ceiling — the last row flush on the glass's floor, further
/// notches inert — and the rescue from the floor hops the cursor
/// into the tail the same way. The keyboard's carousel stays the
/// keyboard's: no notch ever wraps the cursor.
#[test]
fn the_dropdown_wheels_the_content_and_the_keys_own_the_cursor() {
    let dir = temp_dir("dropdown-wheel");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_grove(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // THE CURSOR ROW'S NEEDLE: the gutter `>`, the idle glyph (the
    // grove never summoned — U+25CC), the name.
    let cursor_row = |name: &str| format!("> \u{25cc} {name}");

    // The landing walks to the monitor (`2`), Tab raises the
    // dropdown, the cursor born on the catalog's first row (the
    // monitor's own anchor — t01 rides the strip, so the scroll
    // proofs below read t02's absence instead).
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["[1] dashboard"]);

    let mut writer = master.take_writer().expect("take the pty writer");
    writer
        .write_all(b"2")
        .expect("digit 2 walks to the monitor");
    wait_until(&captured, &["[2] monitor"]);
    writer.write_all(b"\t").expect("Tab raises the dropdown");
    wait_until(&captured, &[" processes · ", &cursor_row("t01")]);

    // THE WHEEL MOVES THE CONTENT: one notch scrolls the glass —
    // t04 to the head, the `>` and t01's whole row scrolled away
    // (the cursor held; the glass moved under it).
    wheel(&mut writer, 1, false);
    wait_until_gone(&captured, &cursor_row("t01"));
    wait_until(&captured, &["t04"]);

    // THE ROW COMES TO THE VIEWPORT: one Arrow HOPS the cursor onto
    // the nearest in-view row (offset 3, the margin's air of two:
    // t06) — the glass HOLDING at t04's head, t01 never returning
    // (the old rescue rewound the whole window; the hop never does).
    writer.write_all(b"\x1b[B").expect("arrow down");
    let start = Instant::now();
    loop {
        let screen = screen_text(&captured);
        if screen.contains(&cursor_row("t06")) && !screen.contains(&cursor_row("t01")) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the arrow never hopped the cursor into the viewport: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE WALK RESUMES: the next arrow steps from the visible row —
    // t06 → t07, the window still holding.
    writer.write_all(b"\x1b[B").expect("arrow down");
    wait_until(&captured, &[&cursor_row("t07")]);

    // THE CEILING: ten notches to the end — the window clamps at
    // `len − budget`, the LAST ROW flush on the glass's floor, the
    // drifted cursor holding (no gutter anywhere near the tail).
    wheel(&mut writer, 10, false);
    let start = Instant::now();
    loop {
        if screen_text(&captured).contains("t26") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the wheel never reached the catalog's end: {:?}",
            screen_text(&captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE FLOOR'S WALLS: two more notches are INERT — the flush park
    // holds, nothing wraps (the sleep before the assert: a poll can
    // pass before a notch is consumed).
    wheel(&mut writer, 2, false);
    std::thread::sleep(Duration::from_millis(300));
    let floor = screen_text(&captured);
    assert!(
        floor.contains("t26") && !floor.contains(&cursor_row("t07")),
        "the floor's walls broke: {floor:?}"
    );
    wheel(&mut writer, 1, false);
    std::thread::sleep(Duration::from_millis(300));
    let after = screen_text(&captured);
    assert_eq!(
        floor.lines().filter(|line| line.contains("t2")).count(),
        after.lines().filter(|line| line.contains("t2")).count(),
        "the wall notch moved the glass: {after:?}"
    );

    // THE RESCUE FROM THE FLOOR: one Arrow HOPS the drifted cursor
    // into the tail — the nearest in-view row (the ceiling's offset
    // of 8, the margin's air: t11), the window HOLDING (the catalog's
    // tail keeps its floor; the head never returns).
    writer.write_all(b"\x1b[B").expect("arrow down");
    let start = Instant::now();
    loop {
        let screen = screen_text(&captured);
        if screen.contains(&cursor_row("t11")) && screen.contains("t26") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the arrow never hopped the cursor out of the floor: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // The farewell rides the dropdown's OWN key first — the modal
    // owns the keys, `q` answers only after the toggle closes it.
    writer.write_all(b"\t").expect("Tab closes the dropdown");
    wait_until_gone(&captured, " processes ");
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
