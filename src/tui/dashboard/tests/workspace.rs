use super::super::table::table_hints;
use super::*;
use unicode_width::UnicodeWidthStr;

#[test]
fn workspace_entries_filter_fold_clamp_and_retire() {
    let world = ["a/api", "a/db", "bare", "z/api"].map(|n| summary(n, State::Idle));
    let category = crate::wire::CategorySummary {
        name: crate::entity::CategoryName::new("web"),
        members: vec![ProcessName::new("a/api"), ProcessName::new("z/api")],
    };
    let mut driver =
        DashboardDriver::new(Box::pin(tokio_stream::pending()), &world, 0, vec![category]);
    let rows = |driver: &mut DashboardDriver| {
        driver
            .render_entries(&world)
            .into_iter()
            .map(|e| match e {
                Entry::Marker { name, folded } => {
                    format!("{}{name}", if folded { "+" } else { "-" })
                }
                Entry::Process(row) => row.name.to_string(),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        rows(&mut driver),
        ["-a", "a/api", "a/db", "bare", "-z", "z/api"]
    );
    driver.toggle_workspace("a", &world);
    assert_eq!(rows(&mut driver), ["+a", "bare", "-z", "z/api"]);
    driver.move_seat(1);
    assert_eq!(rows(&mut driver), ["+a", "-z", "z/api"]);
    driver.table_selected = Some(2);
    driver.hover = Some(2);
    driver.table_search.set_query("z/");
    assert_eq!(rows(&mut driver), ["-z", "z/api"]);
    assert_eq!((driver.table_selected, driver.hover), (Some(1), Some(1)));
    driver.table_search.set_query("");
    assert_eq!(rows(&mut driver), ["+a", "-z", "z/api"]);
    driver.render_entries(&world[2..]);
    assert_eq!(rows(&mut driver), ["-a", "a/api", "-z", "z/api"]);
}

#[test]
fn workspace_marker_styles_hints_and_widths() {
    let mut process = summary("cool space/api", State::Idle);
    process.pinned = true;
    let (widest, preset) = super::super::column_facts(std::slice::from_ref(&process));
    assert_eq!(widest, 10);
    assert_eq!(
        super::super::column_facts(&[summary("a/worker", State::Idle)]).0,
        6
    );
    for (folded, arrow, verb) in [(false, "▼", "collapse"), (true, "▶\u{fe0e}", "expand")] {
        assert_eq!(arrow.width(), 1);
        let entry = Entry::Marker {
            name: "cool space",
            folded,
        };
        let hints = table_hints(Half::Table, 1, Some(entry), false, false, false).unwrap();
        assert_eq!(hints, [("↑/↓", "select"), ("/", "search"), ("enter", verb)]);
        for (selected, hover, color) in [
            (None, None, None),
            (Some(0), None, Some(theme::caret())),
            (Some(0), Some(0), Some(theme::working())),
        ] {
            for width in [80, 120] {
                let rows = table_rows(
                    &[entry, Entry::Process(&process)],
                    &StatsFrame::unsampled(),
                    &crate::cli::glyphs::Glyphs::ASCII,
                    selected,
                    hover,
                    show_disk(width),
                );
                let (air, widths) = columns(width, widest, preset);
                let mut terminal = Terminal::new(TestBackend::new(width, 3)).unwrap();
                terminal
                    .draw(|f| {
                        f.render_widget(
                            Table::new(rows, widths)
                                .header(table_header(show_disk(width)))
                                .column_spacing(air),
                            f.area(),
                        )
                    })
                    .unwrap();
                let buf = terminal.backend().buffer();
                let lines = screen(&terminal);
                let text = &lines[1];
                let pin = lines[2].find('*').unwrap() as u16;
                let name = lines[0].find("name").unwrap() as u16;
                assert_eq!(buf[(pin, 1)].symbol(), arrow);
                assert_eq!(buf[(name, 1)].symbol(), "c");
                assert!(lines[2][usize::from(name)..].starts_with("api "));
                assert_eq!(
                    text.split_whitespace().collect::<String>(),
                    format!(
                        "{}{arrow}coolspace{}",
                        if selected.is_some() { ">" } else { "" },
                        if hover.is_some() { "<" } else { "" }
                    ),
                    "{width}: {text:?}"
                );
                for x in 0..width {
                    let cell = &buf[(x, 1)];
                    assert_eq!(cell.bg, theme::panel_stripe());
                    if cell.symbol() != " " {
                        assert_eq!(cell.modifier.contains(Modifier::DIM), color.is_none());
                        if let Some(color) = color {
                            assert_eq!(cell.fg, color);
                        }
                    }
                }
            }
        }
    }
}
