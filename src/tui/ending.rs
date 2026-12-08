//! The window's endings — the loop's two outcomes. The GOODBYE: the
//! ordinary exit, its finish line the CLI's exact wording (the bare
//! goodbye when no pin stood, the released count named when the
//! goodbye cost pins). The RESTART: the version dialog's choice in
//! flight — the terminal handed back whole, the boot re-running above
//! it (the splash repaints every cell of the glass next), no farewell
//! frame.

use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

/// The loop's outcome: the goodbye carries the farewell prose (the
/// `q` face — `None` keeps the glass, the farewell riding one last
/// frame); the restart carries the terminal itself, the ending's
/// hand-back (the fresh summon lands matched).
pub(super) enum Ending {
    Goodbye(Option<String>),
    Restart(Terminal<CrosstermBackend<std::io::Stdout>>),
}

/// The shutdown's finish line — the CLI's exact wording, composed
/// whole: the bare goodbye when no pin stood, the released count
/// named when the goodbye cost pins. The trailing newline rides in
/// the line (the caller prints it verbatim on the ordinary
/// terminal); the one/many suffix is the CLI's own helper. Pure —
/// the tests pin both shapes.
pub(super) fn goodbye_line(unpinned: usize) -> String {
    match unpinned {
        0 => String::from("daemon shut down\n"),
        count => format!(
            "{count} pin{} released — daemon shut down\n",
            crate::cli::plural(count)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::goodbye_line;

    /// THE GOODBYE'S TWO SHAPES — the CLI's exact wording: bare when
    /// no pin stood, the count named (one pin, many pins) when the
    /// goodbye cost. The trailing newline rides in both.
    #[test]
    fn the_goodbye_speaks_the_cli_wording() {
        assert_eq!(goodbye_line(0), "daemon shut down\n");
        assert_eq!(goodbye_line(1), "1 pin released — daemon shut down\n");
        assert_eq!(goodbye_line(2), "2 pins released — daemon shut down\n");
    }
}
