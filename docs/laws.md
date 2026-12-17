# Laws

The invariants necroproc is built around. Every one of these is enforced by
structure (ownership, types, layering) or by tests; each has at least one
test that starves if the law is broken. When a change bends a law, the law
wins or the law is rewritten here first.

## The wire law

Clients never read the config catalog. The daemon's facts — state, presets,
selection, pid, uptime, last death, geometry — reach clients over the wire
as data; the client renders words from facts. No client code path opens the
YAML, and no server response embeds a config file's raw shape: the
`ProcessSummary` is the fact sheet, and the client's vocabulary is built
from it.

## The mirror law

The client-side terminal never resets across attempts. A client mirrors a
process's screen by replaying the same byte stream the daemon's terminal
consumes — snapshot first, then the live feed — and stays faithful by never
discarding its screen mid-life. Restarts do not re-snapshot: the new
attempt's spawn separator arrives on the same stream and is the boundary.
A window that learns the world resized mirrors its terminals to the new
geometry; it does not start over.

## The schema law

`necroproc.schema.json` is the config contract. It is generated from the
config DTOs (schemars) and checked in; `necroproc schema` re-emits the same
document for a YAML LSP mapping. The file changes only when the config
surface changes, deliberately and in the same commit as the DTOs — never as
a side effect of unrelated work.

## The single-writer rule

A process's screen has exactly one writer at any moment: the attempt's pump
thread (child bytes), or the supervisor's voice (separator banners) — and
the supervisor only speaks when no pump is running (before the pump starts,
or after it is joined). Every write is one message on the screen's
owning thread, taken in order. This is why
banners never interleave with child bytes and why the screen + fan-out
always agree.

## The no-gaps law

Every byte that enters a screen also fans out to subscribers: the
screen's owning thread parses a chunk, then broadcasts it — one message.
A subscriber that arrives late gets a snapshot rendered from the
screen, then the live feed — with no gap between the two, because the
snapshot is the screen's own state and the feed has been accumulating in it
all along. There are no protocol changes for banners or separators: they
ride the same path as child bytes.

## The seat law

The daemon is the resize seat's lock — there is no lock file, no second
source of truth. One holder at a time: a claim is a held SSE stream whose
first event delivers the token; a claim on a held seat refuses. The token
echoes on `POST /resize`; the wrong or missing token refuses. The holder's
stream dropping (clean quit or crash) frees the seat and broadcasts
`resize_seat_freed`; the next claimant picks the seat up. Nobody but the
holder ever sees the token.

## The beat discipline

Timers are stored as absolute instants, re-derived only at mutations. A
steady-state tick compares `now` against the stored deadline; it never
re-derives the schedule from elapsed observations. The carousel note walker
runs on this discipline (scroll steps and the breaths at both ends of the
walk are absolute deadlines, recomputed when the note changes or the note is
replaced), and so does every other rhythm in the tree.

## One vocabulary

A corpse says the same words on every surface. Death reasons have one text
form — the status tree, the TUI's horde strip, and the separator banners all
speak it (`crashed #N (exited (code 0))`, `killed by signal`, `stopped #N
(unpin)`) — and no surface invents a fourth dialect. The degraded faces
joined the law: `degraded health` / `degraded deps` are THE words, the
dashboard table's terse phrases spoken identically by the status tree, the
TUI tree rows, the monitor's live strip, and the progress rows — the
verbose cause forms retired from every state line. The preset's mention
joined too: every surface renders `[<name>]` — the bracket template, the
`preset ` prefix and the quote-wrapped forms retired — save the dashboard
table's preset column, whose header already speaks the role. The
same discipline covers the boot line's geometry order (`rows×cols`
everywhere the daemon speaks geometry).

## The replay-fidelity rule

A dump, an attach snapshot, and a TUI pane are all renders of the same
terminal at the world's current geometry. The stored screen is never re-flowed
into a different shape than the child saw: what the operator reads is what
the child wrote, byte for byte, wrapped at the geometry the child lived in.

## The no-seams rule

No dependency injection, no mocking seams. Behavior is split into functions
small enough to test directly; real effects (PTYs, signals, sockets, PTY
resize ioctls) are exercised by integration E2Es against the real daemon and
the real `poltergeist`. The proof that a test bites is an experiment:
disable the fix, run the test, watch it starve, restore. A test that cannot
starve proves nothing.

## The determinism law

Tests never assert wall-clock positions or exact scroll offsets. They wait
for phase-robust fragments — text that is visible regardless of where a
carousel's walk stands, decoded at a fixed geometry — and they gate on wire
facts (state transitions) for sequencing, never on sleeps alone.
