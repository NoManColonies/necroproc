//! The palette's tests: the per-palette role pins, the ordering
//! and fall laws, the roster's leniency, the mode's arithmetic, the
//! breath's restore, and the boot's resolution — the crate pattern's
//! own tests directory.

use super::Mode;
use super::ModeState;
use super::Palette;

/// A color's weight: the channel sum — crude, but the surface
/// law below only needs ORDERING, and one family of greys orders
/// the same by sum as by the eye.
fn weight(color: ratatui::style::Color) -> u32 {
    match color {
        ratatui::style::Color::Rgb(r, g, b) => r as u32 + g as u32 + b as u32,
        other => panic!("the surfaces are rgb: {other:?}"),
    }
}

/// Every cut on the roster, both modes — the structural laws walk
/// the whole body of [`super::palettes`], not just the launch pair.
fn all_palettes() -> impl Iterator<Item = &'static Palette> {
    super::roster(Mode::Light)
        .iter()
        .chain(super::roster(Mode::Dark).iter())
        .map(|(_, palette)| palette)
}

/// THE SURFACES' ORDER, PER PALETTE: the panel recesses BELOW the
/// page, the stripe sits between floor and page — the
/// distinction never inverts, every shade its own.
#[test]
fn the_surfaces_order_per_palette() {
    for palette in all_palettes() {
        assert!(
            weight(palette.panel) < weight(palette.panel_stripe),
            "the floor is lowest: {palette:?}"
        );
        assert!(
            weight(palette.panel_stripe) < weight(palette.page),
            "the stripe stays under the page: {palette:?}"
        );
        assert_ne!(
            palette.page, palette.panel,
            "the page and the panel are distinct"
        );
    }
}

/// THE RAMPS FALL, PER PALETTE: six steps, each strictly darker
/// than the last — the gradient's whole vocabulary is a descent
/// — and the three logo ramps with them: every word shades from
/// its light end down.
#[test]
fn the_ramps_fall_per_palette() {
    let fall = |ramp: &[ratatui::style::Color]| {
        for pair in ramp.windows(2) {
            assert!(
                weight(pair[0]) > weight(pair[1]),
                "each step darker: {pair:?}"
            );
        }
    };
    for palette in all_palettes() {
        assert_eq!(palette.ramp.len(), 6, "one ramp, six steps");
        fall(&palette.ramp);
        fall(&[
            palette.necro_light,
            super::lerp(palette.necro_light, palette.necro_deep, 7, 3),
            palette.necro_deep,
        ]);
        fall(&[
            palette.skull_light,
            super::lerp(palette.skull_light, palette.skull_deep, 6, 3),
            palette.skull_deep,
        ]);
        fall(&[
            palette.proc_light,
            super::lerp(palette.proc_light, palette.proc_deep, 8, 4),
            palette.proc_deep,
        ]);
    }
}

/// THE DARK SEAT'S EXACT ROLES: the palette today's face, pinned
/// field by field — the surfaces, the ramp's ends, the accents'
/// ANSI slots, the backdrops' RGB, the brand the ramp's brand
/// step.
#[test]
fn the_dark_seat_pins_its_roles() {
    use ratatui::style::Color;
    let p = Palette::DRACULA;
    assert_eq!(p.page, Color::Rgb(0x28, 0x2a, 0x36));
    assert_eq!(p.panel, Color::Rgb(0x21, 0x22, 0x2c));
    assert_eq!(p.panel_stripe, Color::Rgb(0x26, 0x28, 0x37));
    assert_eq!(p.ramp[0], Color::Rgb(0xf5, 0xed, 0xff));
    assert_eq!(p.ramp[5], Color::Rgb(0x47, 0x2a, 0x85));
    assert_eq!(p.brand, Color::Rgb(0xbd, 0x93, 0xf9), "the brand step");
    assert_eq!(p.desync_magenta, Color::Rgb(0xff, 0x79, 0xc6));
    assert_eq!(p.desync_cyan, Color::Rgb(0x8b, 0xe9, 0xfd));
    assert_eq!(p.alive, Color::Green);
    assert_eq!(p.working, Color::Cyan);
    assert_eq!(p.degraded, Color::Yellow);
    assert_eq!(p.crashed, Color::Red);
    assert_eq!(p.alive_backdrop, Color::Rgb(0x50, 0xfa, 0x7b));
    assert_eq!(p.working_backdrop, Color::Rgb(0x8b, 0xe9, 0xfd));
    assert_eq!(p.degraded_backdrop, Color::Rgb(0xf1, 0xfa, 0x8c));
    assert_eq!(p.crashed_backdrop, Color::Rgb(0xff, 0x55, 0x55));
    assert_eq!(p.warn, Color::Yellow);
    assert_eq!(p.error, Color::Red);
    assert_eq!(p.key, Color::White);
    assert_eq!(p.pin, Color::Blue);
    assert_eq!(p.caret, Color::Yellow);
    assert_eq!(p.dim_text, Color::Rgb(0x62, 0x72, 0xa4));
    assert_eq!(p.necro_light, Color::Rgb(0xd9, 0xb8, 0xff));
    assert_eq!(p.necro_deep, Color::Rgb(0x4b, 0x5a, 0x8c));
    assert_eq!(p.skull_light, Color::Rgb(0xf9, 0xf2, 0xe5));
    assert_eq!(p.skull_deep, Color::Rgb(0xa3, 0x92, 0x6f));
    assert_eq!(p.proc_light, Color::Rgb(0xc8, 0xcb, 0xd4));
    assert_eq!(p.proc_deep, Color::Rgb(0x56, 0x5b, 0x6b));
}

/// THE LIGHT SEAT'S EXACT ROLES: the family's light cut, pinned
/// field by field — the wash Dracula's own foreground, the
/// surfaces the light greys, the key the dark seat's own wash as
/// ink, the yellow family the deepened gold, the brand the deep
/// family purple.
#[test]
fn the_light_seat_pins_its_roles() {
    use ratatui::style::Color;
    let p = Palette::DRACULAR_LIGHT;
    assert_eq!(p.page, Color::Rgb(0xf8, 0xf8, 0xf2));
    assert_eq!(p.panel, Color::Rgb(0xe2, 0xe2, 0xdc));
    assert_eq!(p.panel_stripe, Color::Rgb(0xef, 0xef, 0xe8));
    assert_eq!(p.ramp[0], Color::Rgb(0xf2, 0xec, 0xff));
    assert_eq!(p.ramp[5], Color::Rgb(0x3a, 0x1d, 0x56));
    assert_eq!(p.brand, Color::Rgb(0x6c, 0x39, 0x92), "the brand step");
    assert_eq!(p.desync_magenta, Color::Rgb(0xff, 0x79, 0xc6));
    assert_eq!(p.desync_cyan, Color::Rgb(0x8b, 0xe9, 0xfd));
    assert_eq!(p.alive, Color::Green);
    assert_eq!(p.working, Color::Cyan);
    assert_eq!(p.degraded, Color::Rgb(0xb5, 0x89, 0x00), "the gold");
    assert_eq!(p.crashed, Color::Red);
    assert_eq!(p.alive_backdrop, Color::Rgb(0x50, 0xfa, 0x7b));
    assert_eq!(p.working_backdrop, Color::Rgb(0x8b, 0xe9, 0xfd));
    assert_eq!(p.degraded_backdrop, Color::Rgb(0xf1, 0xfa, 0x8c));
    assert_eq!(p.crashed_backdrop, Color::Rgb(0xff, 0x55, 0x55));
    assert_eq!(p.warn, Color::Rgb(0xb5, 0x89, 0x00), "the gold");
    assert_eq!(p.error, Color::Red);
    assert_eq!(p.key, Color::Rgb(0x28, 0x2a, 0x36), "the ink");
    assert_eq!(p.pin, Color::Blue);
    assert_eq!(p.caret, Color::Rgb(0xb5, 0x89, 0x00), "the gold");
    assert_eq!(p.dim_text, Color::Rgb(0x5b, 0x66, 0x90));
    assert_eq!(p.necro_light, Color::Rgb(0x8b, 0x7f, 0xc7));
    assert_eq!(p.necro_deep, Color::Rgb(0x3b, 0x35, 0x68));
    assert_eq!(p.skull_light, Color::Rgb(0xa8, 0x98, 0x78));
    assert_eq!(p.skull_deep, Color::Rgb(0x55, 0x48, 0x3a));
    assert_eq!(p.proc_light, Color::Rgb(0x8a, 0x8f, 0xa0));
    assert_eq!(p.proc_deep, Color::Rgb(0x3a, 0x3e, 0x4c));
}

/// THE LOGO RAMPS' EXACT SHADES — the dark seat's, pinned: the
/// same twenty-one colors the splash has always shaded (the
/// light seat's own ramps pinned by their ends above).
#[test]
fn the_dark_logo_ramps_carry_their_exact_shades() {
    let _breath = super::Swap::install(Palette::DRACULA);
    use ratatui::style::Color;
    let necro = [
        Color::Rgb(0xd9, 0xb8, 0xff),
        Color::Rgb(0xc1, 0xa8, 0xec),
        Color::Rgb(0xaa, 0x99, 0xd9),
        Color::Rgb(0x92, 0x89, 0xc6),
        Color::Rgb(0x7a, 0x79, 0xb2),
        Color::Rgb(0x63, 0x6a, 0x9f),
        Color::Rgb(0x4b, 0x5a, 0x8c),
    ];
    let skull = [
        Color::Rgb(0xf9, 0xf2, 0xe5),
        Color::Rgb(0xe8, 0xdf, 0xcd),
        Color::Rgb(0xd7, 0xcc, 0xb6),
        Color::Rgb(0xc5, 0xb8, 0x9e),
        Color::Rgb(0xb4, 0xa5, 0x87),
        Color::Rgb(0xa3, 0x92, 0x6f),
    ];
    let proc = [
        Color::Rgb(0xc8, 0xcb, 0xd4),
        Color::Rgb(0xb8, 0xbb, 0xc5),
        Color::Rgb(0xa7, 0xab, 0xb6),
        Color::Rgb(0x97, 0x9b, 0xa7),
        Color::Rgb(0x87, 0x8b, 0x98),
        Color::Rgb(0x77, 0x7b, 0x89),
        Color::Rgb(0x66, 0x6b, 0x7a),
        Color::Rgb(0x56, 0x5b, 0x6b),
    ];
    for (k, want) in necro.iter().enumerate() {
        assert_eq!(super::necro_shade(k), *want, "necro shade {k}");
    }
    for (k, want) in skull.iter().enumerate() {
        assert_eq!(super::skull_shade(k), *want, "skull shade {k}");
    }
    for (k, want) in proc.iter().enumerate() {
        assert_eq!(super::proc_shade(k), *want, "proc shade {k}");
    }
}

/// THE LIGHT SEAT'S SPLASH: the same ramps re-cut to inks that
/// read on the light wash — the ends the palette's own fields,
/// each ramp falling, the middle steps the lerp's own
/// arithmetic.
#[test]
fn the_light_logo_ramps_read_on_the_light_wash() {
    let _breath = super::Swap::install(Palette::DRACULAR_LIGHT);
    // The extremes are the palette's own fields; the middles the
    // lerp's — the ramp's FALL pinned above, the ends here.
    assert_eq!(super::necro_shade(0), Palette::DRACULAR_LIGHT.necro_light);
    assert_eq!(super::necro_shade(6), Palette::DRACULAR_LIGHT.necro_deep);
    assert_eq!(super::skull_shade(0), Palette::DRACULAR_LIGHT.skull_light);
    assert_eq!(super::skull_shade(5), Palette::DRACULAR_LIGHT.skull_deep);
    assert_eq!(super::proc_shade(0), Palette::DRACULAR_LIGHT.proc_light);
    assert_eq!(super::proc_shade(7), Palette::DRACULAR_LIGHT.proc_deep);
    // And the words read: every shade stands apart from the wash.
    for level in 0..7 {
        assert_ne!(super::necro_shade(level), Palette::DRACULAR_LIGHT.page);
    }
}

/// THE DE-SYNC TINTS: the dark seat's forty-two exact colors,
/// pinned — the shades each through the magenta and the cyan
/// tint, all distinct, none among the still shades.
#[test]
fn the_desync_tints_carry_their_exact_shades_and_all_differ() {
    let _breath = super::Swap::install(Palette::DRACULA);
    use ratatui::style::Color;

    let magenta = [
        // necro
        Color::Rgb(0xee, 0x95, 0xdf),
        Color::Rgb(0xe4, 0x8e, 0xd7),
        Color::Rgb(0xda, 0x87, 0xce),
        Color::Rgb(0xcf, 0x80, 0xc6),
        Color::Rgb(0xc5, 0x79, 0xbd),
        Color::Rgb(0xbb, 0x72, 0xb5),
        Color::Rgb(0xb0, 0x6b, 0xad),
        // skull
        Color::Rgb(0xfc, 0xae, 0xd4),
        Color::Rgb(0xf5, 0xa6, 0xc9),
        Color::Rgb(0xee, 0x9d, 0xbf),
        Color::Rgb(0xe6, 0x95, 0xb5),
        Color::Rgb(0xde, 0x8c, 0xaa),
        Color::Rgb(0xd7, 0x84, 0xa0),
        // proc
        Color::Rgb(0xe7, 0x9d, 0xcc),
        Color::Rgb(0xe0, 0x96, 0xc6),
        Color::Rgb(0xd9, 0x8f, 0xbf),
        Color::Rgb(0xd2, 0x88, 0xb8),
        Color::Rgb(0xcb, 0x81, 0xb2),
        Color::Rgb(0xc4, 0x7a, 0xab),
        Color::Rgb(0xbc, 0x73, 0xa5),
        Color::Rgb(0xb5, 0x6c, 0x9e),
    ];
    let cyan = [
        // necro
        Color::Rgb(0xad, 0xd4, 0xfe),
        Color::Rgb(0xa3, 0xcd, 0xf6),
        Color::Rgb(0x99, 0xc6, 0xed),
        Color::Rgb(0x8e, 0xbf, 0xe5),
        Color::Rgb(0x84, 0xb8, 0xdc),
        Color::Rgb(0x7a, 0xb1, 0xd4),
        Color::Rgb(0x6f, 0xaa, 0xcc),
        // skull
        Color::Rgb(0xbb, 0xed, 0xf3),
        Color::Rgb(0xb4, 0xe5, 0xe8),
        Color::Rgb(0xac, 0xdc, 0xde),
        Color::Rgb(0xa4, 0xd4, 0xd3),
        Color::Rgb(0x9d, 0xcb, 0xc9),
        Color::Rgb(0x96, 0xc3, 0xbf),
        // proc
        Color::Rgb(0xa6, 0xdc, 0xeb),
        Color::Rgb(0x9f, 0xd5, 0xe5),
        Color::Rgb(0x97, 0xce, 0xde),
        Color::Rgb(0x90, 0xc7, 0xd7),
        Color::Rgb(0x89, 0xc0, 0xd1),
        Color::Rgb(0x82, 0xb9, 0xca),
        Color::Rgb(0x7b, 0xb2, 0xc4),
        Color::Rgb(0x74, 0xab, 0xbd),
    ];
    let shades: Vec<Color> = (0..7)
        .map(super::necro_shade)
        .chain((0..6).map(super::skull_shade))
        .chain((0..8).map(super::proc_shade))
        .collect();
    let mut tinted = Vec::with_capacity(42);
    for (k, shade) in shades.iter().copied().enumerate() {
        let m = super::tint_toward(shade, Palette::DRACULA.desync_magenta);
        assert_eq!(m, magenta[k], "the magenta tint of shade {k}");
        let c = super::tint_toward(shade, Palette::DRACULA.desync_cyan);
        assert_eq!(c, cyan[k], "the cyan tint of shade {k}");
        tinted.push(m);
        tinted.push(c);
    }
    for (i, tint) in tinted.iter().enumerate() {
        assert!(
            !shades.contains(tint),
            "tint {i} is one of the shades: {tint:?}"
        );
        for (j, other) in tinted.iter().enumerate() {
            assert!(i == j || tint != other, "tints {i} and {j} collide");
        }
    }
}

/// THE ROSTER'S LAW: the launch pair speaks its names (kebab,
/// the config's and the rows' own words), the curated families
/// following; an unknown name is the layer absent — the default
/// serves; the resolution's own ladder is pick > snapshot >
/// default, per mode.
#[test]
fn the_roster_resolves_leniently_and_the_ladder_holds() {
    use super::default_name;
    use super::default_palette;
    use super::palette_of;
    use super::resolve;
    use super::resolve_name;
    use super::roster;

    // The launch pair leads, the curated cuts follow: nine seats
    // per mode, the heads the user ruled.
    assert_eq!(roster(Mode::Dark).len(), 9, "the dark seat's body");
    assert_eq!(roster(Mode::Light).len(), 9, "the light seat's body");
    assert_eq!(default_name(Mode::Dark), "dracula");
    assert_eq!(default_name(Mode::Light), "dracular-light");
    assert_eq!(default_palette(Mode::Dark), Palette::DRACULA);
    assert_eq!(default_palette(Mode::Light), Palette::DRACULAR_LIGHT);

    // The known names resolve to their palettes.
    assert_eq!(palette_of(Mode::Dark, "dracula"), Palette::DRACULA);
    assert_eq!(
        palette_of(Mode::Light, "dracular-light"),
        Palette::DRACULAR_LIGHT
    );

    // The leniency floor: unknown and absent fall to the default.
    assert_eq!(palette_of(Mode::Dark, "nonsense"), Palette::DRACULA);
    assert_eq!(palette_of(Mode::Light, ""), Palette::DRACULAR_LIGHT);

    // THE LADDER: the pick wins over the snapshot, the snapshot
    // over the default — per mode, the other mode's entries
    // inert.
    assert_eq!(resolve_name(Mode::Dark, Some("dracula"), None), "dracula");
    assert_eq!(resolve_name(Mode::Dark, None, Some("dracula")), "dracula");
    assert_eq!(resolve_name(Mode::Dark, None, None), "dracula");
    assert_eq!(resolve_name(Mode::Light, None, None), "dracular-light");
    assert_eq!(
        resolve(Mode::Light, Some("dracular-light"), Some("dracula")),
        Palette::DRACULAR_LIGHT,
        "the pick outranks the snapshot"
    );
}

/// THE ROSTER'S SHAPE: the curated membership per mode — the ruled
/// pair leading, the Ghostty families following — the heads the
/// launch seats, every name kebab and unique, and `roster_names`
/// speaking exactly `roster`'s words in the roster's own order (the
/// dialog's rows and the config's leaves say these words and no
/// others).
#[test]
fn the_roster_carries_the_curated_membership_per_mode() {
    use super::default_name;
    use super::roster;
    use super::roster_names;

    for (mode, head) in [(Mode::Dark, "dracula"), (Mode::Light, "dracular-light")] {
        let table = roster(mode);
        let names = roster_names(mode);
        assert_eq!(
            names.len(),
            table.len(),
            "the spoken list and the table agree: {mode:?}"
        );
        for ((spoken, _), name) in table.iter().zip(names.iter()) {
            assert_eq!(spoken, name, "the same word in the same order: {mode:?}");
            assert!(
                spoken.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                "kebab only: {spoken}"
            );
        }
        let mut sorted = names.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len(), "the names are unique: {mode:?}");
        assert_eq!(names[0], head, "the head leads: {mode:?}");
        assert_eq!(default_name(mode), head, "the default is the head");
    }
    // And a name never serves both modes — the pairing face is one
    // cut per family per mode.
    let mut both = roster_names(Mode::Dark).to_vec();
    both.extend_from_slice(roster_names(Mode::Light));
    both.sort_unstable();
    let before = both.len();
    both.dedup();
    assert_eq!(both.len(), before, "no name serves both modes");
}

/// THE CURATED NAMES RESOLVE: every roster name finds its own
/// palette in its own mode, and a name in the WRONG mode's leaf
/// reads the mode's head — the mode-scoped leniency, a mode's
/// other themes a flip away, never a cross-family resolve.
#[test]
fn every_curated_name_resolves_in_its_mode_alone() {
    use super::palette_of;
    use super::roster;

    for (mode, head) in [
        (Mode::Dark, Palette::DRACULA),
        (Mode::Light, Palette::DRACULAR_LIGHT),
    ] {
        for (spoken, palette) in roster(mode) {
            assert_eq!(
                palette_of(mode, spoken),
                *palette,
                "{spoken} resolves to its own cut in {mode:?}"
            );
        }
        // The wrong-mode probe: every OTHER roster's name reads the
        // head in this mode.
        let other = match mode {
            Mode::Dark => Mode::Light,
            Mode::Light => Mode::Dark,
        };
        for (foreign, _) in roster(other) {
            assert_eq!(
                palette_of(mode, foreign),
                head,
                "{foreign} is not {mode:?}'s word — the head serves"
            );
        }
    }
}

/// THE BACKDROPS' FOUR VOICES AND THE BRAND'S INVERSION, PER
/// PALETTE: the ripple's backdrop twins are pairwise distinct (each
/// state family tints toward its own body) and the brand reads as
/// the theme's inversion of the field — the corner blocks'
/// background differing from every surface the page speaks.
#[test]
fn the_backdrops_differ_and_the_brand_inverts_the_field_per_palette() {
    for palette in all_palettes() {
        let backdrops = [
            palette.alive_backdrop,
            palette.working_backdrop,
            palette.degraded_backdrop,
            palette.crashed_backdrop,
        ];
        for (i, a) in backdrops.iter().enumerate() {
            for b in backdrops.iter().skip(i + 1) {
                assert_ne!(a, b, "the backdrops differ: {palette:?}");
            }
        }
        assert_ne!(
            palette.brand, palette.page,
            "the brand inverts: {palette:?}"
        );
        assert_ne!(
            palette.brand, palette.panel,
            "the brand inverts: {palette:?}"
        );
        assert_ne!(
            palette.brand, palette.panel_stripe,
            "the brand inverts: {palette:?}"
        );
    }
}

/// THE MODE'S ARITHMETIC: the flip is the other mode, the index
/// the tables' slot, the default dark — no config at all boots
/// today's face.
#[test]
fn the_mode_flips_and_boots_dark() {
    assert_eq!(Mode::DEFAULT, Mode::Dark);
    assert_eq!(Mode::Dark.flip(), Mode::Light);
    assert_eq!(Mode::Light.flip(), Mode::Dark);
    assert_eq!(Mode::Light.flip().flip(), Mode::Light);
    assert_eq!(Mode::Light.index(), 0);
    assert_eq!(Mode::Dark.index(), 1);
}

/// THE BREATH'S LAW: the swap points the active palette
/// elsewhere for its lifetime and restores the previous at the
/// drop — the readers see the hovered palette inside, the
/// session's own outside, and a dropped breath leaves nothing
/// behind.
#[test]
fn the_swap_restores_at_the_drop() {
    super::set_active(Palette::DRACULA);
    assert_eq!(super::page(), Palette::DRACULA.page);
    {
        let _breath = super::Swap::install(Palette::DRACULAR_LIGHT);
        assert_eq!(super::page(), Palette::DRACULAR_LIGHT.page);
        assert_eq!(super::key(), Palette::DRACULAR_LIGHT.key);
    }
    assert_eq!(super::page(), Palette::DRACULA.page, "restored whole");
    assert_eq!(super::key(), Palette::DRACULA.key, "restored whole");
}

/// THE BOOT'S RESOLUTION: the snapshot read maps the config's
/// strings through the roster — known names kept (as the
/// roster's own), unknown and absent layers dropped — and the
/// boot install points the active palette at the mode the source
/// chain names (absent, the dark default). The read rides an
/// EXPLICIT config path (the whole search, the ambient home
/// inert), so the pin is the file's own words alone.
#[test]
fn the_boot_installs_the_dark_resolution_from_the_snapshot() {
    let dir = std::env::temp_dir().join(format!("necroproc-theme-boot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let bare = dir.join("bare.yaml");
    std::fs::write(&bare, "server:\n  socket: /tmp/t.sock\n\nprocesses: []\n")
        .expect("write the bare config");
    assert_eq!(
        super::read_boot(Some(&bare), None),
        ([None, None], None),
        "no section, no layers, no source"
    );

    let named = dir.join("named.yaml");
    std::fs::write(
            &named,
            "server:\n  socket: /tmp/t.sock\nui:\n  theme:\n    light: dracular-light\n    dark: nonsense\n\nprocesses: []\n",
        )
        .expect("write the named config");
    assert_eq!(
        super::read_boot(Some(&named), None),
        ([Some("dracular-light"), None], None),
        "the known name kept, the unknown dropped, the source unnamed"
    );

    // THE SOURCE LEAF: the `default` word rides the same read —
    // pinned values kept as the chain's vocabulary, an unknown word
    // failing the layer WHOLE (the two-face law: the names ride the
    // failing layer down, the mode's defaults serve).
    let lit = dir.join("lit.yaml");
    std::fs::write(
            &lit,
            "server:\n  socket: /tmp/t.sock\nui:\n  theme:\n    default: light\n    dark: dracula\n\nprocesses: []\n",
        )
        .expect("write the lit config");
    assert_eq!(
        super::read_boot(Some(&lit), None),
        (
            [None, Some("dracula")],
            Some(crate::config::DefaultMode::Light)
        ),
        "the source kept beside the names"
    );
    let unknown = dir.join("unknown.yaml");
    std::fs::write(
            &unknown,
            "server:\n  socket: /tmp/t.sock\nui:\n  theme:\n    default: nonsense\n    dark: dracula\n\nprocesses: []\n",
        )
        .expect("write the unknown-source config");
    assert_eq!(
        super::read_boot(Some(&unknown), None),
        ([None, None], None),
        "an unknown source word fails the layer whole"
    );

    // The boot install: the DARK mode resolves (the chain's own
    // default), the palette the roster's.
    super::install_boot(Some(&named), None);
    assert_eq!(
        super::active(),
        Palette::DRACULA,
        "the dark resolution serves the boot"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// THE SOURCE'S PARSE: the env layer's word — kebab, the three
/// values, anything else (wrong word, empty, absent) skipped. The
/// value rides in as a parameter: the process env is never
/// touched, so parallel tests stay honest.
#[test]
fn the_mode_source_word_parses_kebab_or_skips() {
    use super::parse_mode_word;
    assert_eq!(
        parse_mode_word(Some("system")),
        Some(crate::config::DefaultMode::System),
    );
    assert_eq!(
        parse_mode_word(Some("light")),
        Some(crate::config::DefaultMode::Light),
    );
    assert_eq!(
        parse_mode_word(Some("dark")),
        Some(crate::config::DefaultMode::Dark),
    );
    assert_eq!(parse_mode_word(Some("nonsense")), None, "unknown skips");
    assert_eq!(parse_mode_word(Some("")), None, "empty skips");
    assert_eq!(parse_mode_word(None), None, "absent skips");
}

/// THE SOURCE CHAIN'S TABLE: the named source (env first, config
/// second, the two OR'd at the install) picks the boot's mode STATE —
/// `light` and `dark` pin it, `system` trusts the machine's
/// appearance (its answer carried), an unpinned chain or an
/// unreadable machine reads the dark default pinned. The appearance
/// rides in as a parameter: the OS ask is the boot's own edge, never
/// the pins'.
#[test]
fn the_source_chain_names_the_boot_mode() {
    use super::resolve_state;
    use crate::config::DefaultMode;
    let dark = Some(Mode::Dark);
    let light = Some(Mode::Light);
    let none = None;
    // The pinned leaves speak themselves, appearance irrelevant.
    assert_eq!(
        resolve_state(Some(DefaultMode::Light), dark),
        ModeState::Light
    );
    assert_eq!(
        resolve_state(Some(DefaultMode::Dark), light),
        ModeState::Dark
    );
    // `system` trusts the machine — the answer carried as the
    // following state's mode — and an unreadable machine (the
    // headless, the unspecified) falls to dark, still following.
    assert_eq!(
        resolve_state(Some(DefaultMode::System), light),
        ModeState::System(Mode::Light)
    );
    assert_eq!(
        resolve_state(Some(DefaultMode::System), dark),
        ModeState::System(Mode::Dark)
    );
    assert_eq!(
        resolve_state(Some(DefaultMode::System), none),
        ModeState::System(Mode::Dark)
    );
    // The unpinned chain reads the dark default pinned — the bare law.
    assert_eq!(resolve_state(None, light), ModeState::Dark);
    assert_eq!(resolve_state(None, none), ModeState::Dark);
}

/// THE FILE'S READ AGAINST THE ROSTER: the ui document maps through
/// the ONE law the boot and the live ear share — known names kept as
/// the roster's own, unknown and absent dropped (the mode's default
/// serves), a document with no theme section reading the layer
/// absent whole. Pure over the parsed structs: no file, no env.
#[test]
fn the_ui_document_maps_through_the_shared_snapshot_law() {
    use super::snapshot_of;
    use crate::config::DefaultMode;
    use crate::config::Ui;
    use crate::config::UiTheme;

    // No theme section: the layer absent whole.
    let bare = Ui::default();
    assert_eq!(snapshot_of(&bare), ([None, None], None));

    // The names and the source leaf ride one law.
    let named = Ui {
        theme: Some(UiTheme {
            default: Some(DefaultMode::Dark),
            light: Some("gruvbox-light".to_owned()),
            dark: Some("nonsense".to_owned()),
        }),
        ..Ui::default()
    };
    assert_eq!(
        snapshot_of(&named),
        ([Some("gruvbox-light"), None], Some(DefaultMode::Dark)),
        "the known name kept, the unknown dropped, the source kept"
    );
}

/// THE LIVE RE-RESOLVE'S DOOR: the state the chain names NOW — the
/// same resolve the boot speaks, the env still first. The pinned
/// leaves speak themselves (the machine's ask is the boot's own
/// edge, never the pins' — `system` delegates to the source chain,
/// whose table the test above holds).
#[test]
fn the_state_of_door_names_the_pinned_leaves() {
    use super::state_of;
    use crate::config::DefaultMode;
    assert_eq!(state_of(Some(DefaultMode::Light)), ModeState::Light);
    assert_eq!(state_of(Some(DefaultMode::Dark)), ModeState::Dark);
    assert_eq!(
        state_of(None),
        ModeState::Dark,
        "the unpinned chain's bare law"
    );
}
