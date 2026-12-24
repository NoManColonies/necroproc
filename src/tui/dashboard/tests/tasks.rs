use super::*;
use crate::entity::CategoryName;
use crate::wire::TaskSummary;

fn task(name: &str, state: State) -> TaskSummary {
    TaskSummary {
        name: ProcessName::new(name),
        pid: (state == State::Alive).then_some(123),
        state,
        categories: vec![],
    }
}

#[test]
fn tasks_sit_between_roots_and_shared_processes() {
    let mut a = summary("a", State::Alive);
    let mut b = summary("b", State::Alive);
    let mut db = summary("db", State::Alive);
    a.depends_on.push(db.name.clone());
    b.depends_on.push(db.name.clone());
    db.depends_on.push(ProcessName::new("store"));
    let world = [a, b, db, summary("store", State::Alive)];
    let tasks = [
        task("aborted", State::Banished),
        task("build", State::Alive),
        task("check", State::Done),
        task("failed", State::Crashed(CrashReason::Exited(Some(7)))),
        task("unseen", State::Idle),
    ];
    for glyphs in [&Glyphs::ASCII, &Glyphs::NERD] {
        let rows = tree_rows_named(&world, &tasks, None, glyphs, 0, None, Membership::Living);
        let width = rows.iter().map(|(row, _)| row.width()).max().unwrap();
        let mut labels = vec![];
        for (row, owner) in &rows {
            if owner.is_none() {
                assert_eq!(row.width(), width);
                assert_eq!(row.spans.len(), 1);
                assert_eq!(row.spans[0].style.fg, None);
                assert_eq!(row.spans[0].style.add_modifier, Modifier::DIM);
                labels.push(row.to_string().trim_matches('─').trim().to_owned());
            }
        }
        assert_eq!(labels, ["processes", "tasks", "shared"]);
        assert_eq!(rows[6].0.to_string(), "● build · alive · pid 123");
        assert_eq!(rows[7].0.to_string(), "○ check · done");
        assert_eq!(
            rows[8].0.to_string(),
            "◉ failed · crashed — exited (code 7)"
        );
        assert!(rows[9].0.to_string().starts_with("── shared "));
    }
}

#[test]
fn tasks_filter_by_label_and_only_the_row_backspaces() {
    let ops = CategoryName::new("ops");
    let mut job = task("job", State::Rising);
    job.categories.push(ops.clone());
    let tasks = [job, task("other", State::Done)];
    let draw = |tasks: &[TaskSummary], tick| {
        tree_rows_named(
            &[],
            tasks,
            Some(&ops),
            &Glyphs::ASCII,
            tick,
            Some(&Default::default()),
            Membership::Living,
        )
    };
    assert_eq!(draw(&tasks, 0)[2].0.to_string(), "○ job · rising");
    let (rows, owners): (Vec<_>, Vec<_>) = draw(&tasks, 1).into_iter().unzip();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2].to_string(), "◉ job · rising");
    let mut leavers = super::super::leaver::Leavers::new();
    let now = std::time::Instant::now();
    leavers.sight(&rows, &owners, None, now, &|_| true);
    let (empty, names): (Vec<_>, Vec<_>) = draw(&tasks[1..], 1).into_iter().unzip();
    assert_eq!(empty.len(), 1);
    leavers.sight(&empty, &names, None, now, &|_| true);
    assert_eq!(leavers.flying().len(), 1);
    assert_eq!(leavers.flying()[0].line, rows[2]);
}

#[test]
fn tasks_refresh_hint_has_its_own_focus_and_availability() {
    use super::super::tree::tree_hints;
    assert_eq!(
        tree_hints(true, false, false, true),
        Some(vec![("r", "refresh")])
    );
    assert_eq!(tree_hints(false, true, false, true), None);
    assert_eq!(tree_hints(true, true, true, true), None);
    assert_eq!(tree_hints(true, false, false, false), None);
}
