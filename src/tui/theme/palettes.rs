//! The palettes: the roster's whole body of cuts, one [`Palette`]
//! const per spoken name — data beside the laws, the laws staying in
//! the parent module. Each cut reads the family's published Ghostty
//! theme for its surfaces (the page the theme's own background, the
//! panel and stripe the background ramp's darker face — crafted
//! between official shades where the family publishes none) and its
//! accents for the ripple backdrops' RGB bodies; the ramps, the
//! brand, the dim and the logo inks are necroproc's own voices
//! re-cut from the family's colors. The dark seats keep the
//! interface's fg voices on the terminal's ANSI (the fg agreeing
//! with the child pane's own colors); the light seats keep that law
//! where the wash can carry it and re-cut the yellow family and the
//! key's ink where it cannot. The pairing face: set Ghostty to the
//! family's theme and necroproc to the same-named preset, and chrome
//! and child agree.

use super::Palette;
use ratatui::style::Color;

impl Palette {
    /// THE DARK SEAT — the tree's own Dracula cut, today's face
    /// verbatim. The surfaces the purple-leaning greys the family
    /// orders; the accents the terminal's ANSI slots; the backdrops
    /// Dracula's own RGB; the brand the ramp's third step.
    #[allow(clippy::excessive_precision)]
    pub(crate) const DRACULA: Palette = Palette {
        page: Color::Rgb(0x28, 0x2a, 0x36),
        panel: Color::Rgb(0x21, 0x22, 0x2c),
        panel_stripe: Color::Rgb(0x26, 0x28, 0x37),
        ramp: [
            Color::Rgb(0xf5, 0xed, 0xff),
            Color::Rgb(0xd9, 0xb8, 0xff),
            Color::Rgb(0xbd, 0x93, 0xf9),
            Color::Rgb(0x8f, 0x5f, 0xe8),
            Color::Rgb(0x6a, 0x3f, 0xc0),
            Color::Rgb(0x47, 0x2a, 0x85),
        ],
        desync_magenta: Color::Rgb(0xff, 0x79, 0xc6),
        desync_cyan: Color::Rgb(0x8b, 0xe9, 0xfd),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Yellow,
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x50, 0xfa, 0x7b),
        working_backdrop: Color::Rgb(0x8b, 0xe9, 0xfd),
        degraded_backdrop: Color::Rgb(0xf1, 0xfa, 0x8c),
        crashed_backdrop: Color::Rgb(0xff, 0x55, 0x55),
        warn: Color::Yellow,
        error: Color::Red,
        key: Color::White,
        pin: Color::Blue,
        caret: Color::Yellow,
        dim_text: Color::Rgb(0x62, 0x72, 0xa4),
        // The ramp's third step — the brand voice.
        brand: Color::Rgb(0xbd, 0x93, 0xf9),
        necro_light: Color::Rgb(0xd9, 0xb8, 0xff),
        necro_deep: Color::Rgb(0x4b, 0x5a, 0x8c),
        skull_light: Color::Rgb(0xf9, 0xf2, 0xe5),
        skull_deep: Color::Rgb(0xa3, 0x92, 0x6f),
        proc_light: Color::Rgb(0xc8, 0xcb, 0xd4),
        proc_deep: Color::Rgb(0x56, 0x5b, 0x6b),
    };

    /// GRUVBOX DARK — the family's "Gruvbox Dark" theme: the
    /// surfaces the published background ramp (the panel bg0-h,
    /// the stripe crafted between it and the page), the backdrops
    /// the bright accents' RGB, the brand the ramp's muted purple
    /// step.
    pub(crate) const GRUVBOX_DARK: Palette = Palette {
        page: Color::Rgb(0x28, 0x28, 0x28),
        panel: Color::Rgb(0x1d, 0x20, 0x21),
        panel_stripe: Color::Rgb(0x23, 0x24, 0x20),
        ramp: [
            Color::Rgb(0xf2, 0xdb, 0xe4),
            Color::Rgb(0xd3, 0x86, 0x9b),
            Color::Rgb(0xb1, 0x62, 0x86),
            Color::Rgb(0x8f, 0x4d, 0x6e),
            Color::Rgb(0x6d, 0x3a, 0x54),
            Color::Rgb(0x4b, 0x27, 0x39),
        ],
        desync_magenta: Color::Rgb(0xd3, 0x86, 0x9b),
        desync_cyan: Color::Rgb(0x8e, 0xc0, 0x7c),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Yellow,
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0xb8, 0xbb, 0x26),
        working_backdrop: Color::Rgb(0x8e, 0xc0, 0x7c),
        degraded_backdrop: Color::Rgb(0xfa, 0xbd, 0x2f),
        crashed_backdrop: Color::Rgb(0xfb, 0x49, 0x34),
        warn: Color::Yellow,
        error: Color::Red,
        key: Color::White,
        pin: Color::Blue,
        caret: Color::Yellow,
        dim_text: Color::Rgb(0xa8, 0x99, 0x84),
        brand: Color::Rgb(0xb1, 0x62, 0x86),
        necro_light: Color::Rgb(0xd3, 0x86, 0x9b),
        necro_deep: Color::Rgb(0x6d, 0x3a, 0x54),
        skull_light: Color::Rgb(0xeb, 0xdb, 0xb2),
        skull_deep: Color::Rgb(0xa8, 0x99, 0x84),
        proc_light: Color::Rgb(0x92, 0x83, 0x74),
        proc_deep: Color::Rgb(0x50, 0x49, 0x45),
    };

    /// NORD — the family's "Nord" theme: the page the polar-night
    /// base, the panel and stripe the darker face the family
    /// publishes no official shade for (crafted between), the
    /// backdrops the frost and storm accents' RGB, the brand the
    /// frost cyan.
    pub(crate) const NORD: Palette = Palette {
        page: Color::Rgb(0x2e, 0x34, 0x40),
        panel: Color::Rgb(0x27, 0x2c, 0x36),
        panel_stripe: Color::Rgb(0x2c, 0x33, 0x41),
        ramp: [
            Color::Rgb(0xd8, 0xea, 0xfa),
            Color::Rgb(0xa3, 0xc7, 0xe0),
            Color::Rgb(0x88, 0xc0, 0xd0),
            Color::Rgb(0x81, 0xa1, 0xc1),
            Color::Rgb(0x5e, 0x81, 0xac),
            Color::Rgb(0x43, 0x5e, 0x87),
        ],
        desync_magenta: Color::Rgb(0xb4, 0x8e, 0xad),
        desync_cyan: Color::Rgb(0x8f, 0xbc, 0xbb),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Yellow,
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0xa3, 0xbe, 0x8c),
        working_backdrop: Color::Rgb(0x88, 0xc0, 0xd0),
        degraded_backdrop: Color::Rgb(0xeb, 0xcb, 0x8b),
        crashed_backdrop: Color::Rgb(0xbf, 0x61, 0x6a),
        warn: Color::Yellow,
        error: Color::Red,
        key: Color::White,
        pin: Color::Blue,
        caret: Color::Yellow,
        dim_text: Color::Rgb(0x59, 0x63, 0x77),
        brand: Color::Rgb(0x88, 0xc0, 0xd0),
        necro_light: Color::Rgb(0xa3, 0xc7, 0xe0),
        necro_deep: Color::Rgb(0x43, 0x5e, 0x87),
        skull_light: Color::Rgb(0xe5, 0xe9, 0xf0),
        skull_deep: Color::Rgb(0x7c, 0x87, 0xa0),
        proc_light: Color::Rgb(0xd8, 0xde, 0xe9),
        proc_deep: Color::Rgb(0x4c, 0x56, 0x6a),
    };

    /// TOKYO NIGHT — the family's "TokyoNight Night" theme: the
    /// panel the theme's own darker background, the stripe crafted
    /// between, the backdrops the night accents' RGB, the dim the
    /// family's comment grey, the brand the signature blue.
    pub(crate) const TOKYO_NIGHT: Palette = Palette {
        page: Color::Rgb(0x1a, 0x1b, 0x26),
        panel: Color::Rgb(0x15, 0x16, 0x1e),
        panel_stripe: Color::Rgb(0x18, 0x1a, 0x25),
        ramp: [
            Color::Rgb(0xdd, 0xd3, 0xfb),
            Color::Rgb(0xc7, 0xa9, 0xff),
            Color::Rgb(0xbb, 0x9a, 0xf7),
            Color::Rgb(0x9d, 0x7f, 0xd0),
            Color::Rgb(0x7a, 0x5d, 0xb8),
            Color::Rgb(0x58, 0x40, 0x9a),
        ],
        desync_magenta: Color::Rgb(0xbb, 0x9a, 0xf7),
        desync_cyan: Color::Rgb(0x7d, 0xcf, 0xff),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Yellow,
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x9e, 0xce, 0x6a),
        working_backdrop: Color::Rgb(0x7d, 0xcf, 0xff),
        degraded_backdrop: Color::Rgb(0xe0, 0xaf, 0x68),
        crashed_backdrop: Color::Rgb(0xf7, 0x76, 0x8e),
        warn: Color::Yellow,
        error: Color::Red,
        key: Color::White,
        pin: Color::Blue,
        caret: Color::Yellow,
        dim_text: Color::Rgb(0x56, 0x5f, 0x89),
        brand: Color::Rgb(0x7a, 0xa2, 0xf7),
        necro_light: Color::Rgb(0xc7, 0xa9, 0xff),
        necro_deep: Color::Rgb(0x46, 0x51, 0x8f),
        skull_light: Color::Rgb(0xc0, 0xca, 0xf5),
        skull_deep: Color::Rgb(0x6b, 0x74, 0xa0),
        proc_light: Color::Rgb(0xa9, 0xb1, 0xd6),
        proc_deep: Color::Rgb(0x34, 0x3a, 0x55),
    };

    /// CATPPUCCIN MOCHA — the family's "Catppuccin Mocha" theme:
    /// the surfaces the published crust/mantle/base ramp, the
    /// backdrops the pastel accents' RGB, the dim the overlay
    /// voice, the brand the mauve.
    pub(crate) const CATPPUCCIN_MOCHA: Palette = Palette {
        page: Color::Rgb(0x1e, 0x1e, 0x2e),
        panel: Color::Rgb(0x11, 0x11, 0x1b),
        panel_stripe: Color::Rgb(0x18, 0x18, 0x25),
        ramp: [
            Color::Rgb(0xe6, 0xdc, 0xff),
            Color::Rgb(0xcb, 0xa6, 0xf7),
            Color::Rgb(0xa8, 0x87, 0xda),
            Color::Rgb(0x8a, 0x68, 0xbb),
            Color::Rgb(0x6c, 0x4c, 0x99),
            Color::Rgb(0x4e, 0x35, 0x77),
        ],
        desync_magenta: Color::Rgb(0xf5, 0xc2, 0xe7),
        desync_cyan: Color::Rgb(0x94, 0xe2, 0xd5),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Yellow,
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0xa6, 0xe3, 0xa1),
        working_backdrop: Color::Rgb(0x94, 0xe2, 0xd5),
        degraded_backdrop: Color::Rgb(0xf9, 0xe2, 0xaf),
        crashed_backdrop: Color::Rgb(0xf3, 0x8b, 0xa8),
        warn: Color::Yellow,
        error: Color::Red,
        key: Color::White,
        pin: Color::Blue,
        caret: Color::Yellow,
        dim_text: Color::Rgb(0x6c, 0x70, 0x86),
        brand: Color::Rgb(0xcb, 0xa6, 0xf7),
        necro_light: Color::Rgb(0xcb, 0xa6, 0xf7),
        necro_deep: Color::Rgb(0x41, 0x41, 0x6b),
        skull_light: Color::Rgb(0xf5, 0xe0, 0xdc),
        skull_deep: Color::Rgb(0x8c, 0x70, 0x60),
        proc_light: Color::Rgb(0xba, 0xc2, 0xde),
        proc_deep: Color::Rgb(0x58, 0x5b, 0x70),
    };

    /// KANAGAWA — the family's "Kanagawa Wave" theme: the page the
    /// sumi-ink body, the panel the theme's own darkest ink, the
    /// stripe crafted between, the backdrops the wave accents' RGB,
    /// the dim the fuji grey, the brand the oni violet.
    pub(crate) const KANAGAWA: Palette = Palette {
        page: Color::Rgb(0x1f, 0x1f, 0x28),
        panel: Color::Rgb(0x09, 0x06, 0x18),
        panel_stripe: Color::Rgb(0x16, 0x16, 0x1f),
        ramp: [
            Color::Rgb(0xdd, 0xce, 0xf2),
            Color::Rgb(0x95, 0x7f, 0xb8),
            Color::Rgb(0x7a, 0x64, 0xa0),
            Color::Rgb(0x61, 0x4d, 0x84),
            Color::Rgb(0x48, 0x39, 0x6a),
            Color::Rgb(0x32, 0x28, 0x4e),
        ],
        desync_magenta: Color::Rgb(0x95, 0x7f, 0xb8),
        desync_cyan: Color::Rgb(0x7a, 0xa8, 0x9f),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Yellow,
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x98, 0xbb, 0x6c),
        working_backdrop: Color::Rgb(0x7f, 0xb4, 0xca),
        degraded_backdrop: Color::Rgb(0xe6, 0xc3, 0x84),
        crashed_backdrop: Color::Rgb(0xe8, 0x24, 0x24),
        warn: Color::Yellow,
        error: Color::Red,
        key: Color::White,
        pin: Color::Blue,
        caret: Color::Yellow,
        dim_text: Color::Rgb(0x72, 0x71, 0x69),
        brand: Color::Rgb(0x95, 0x7f, 0xb8),
        necro_light: Color::Rgb(0x95, 0x7f, 0xb8),
        necro_deep: Color::Rgb(0x22, 0x32, 0x49),
        skull_light: Color::Rgb(0xdc, 0xd7, 0xba),
        skull_deep: Color::Rgb(0x6e, 0x6a, 0x5e),
        proc_light: Color::Rgb(0xc8, 0xc0, 0x93),
        proc_deep: Color::Rgb(0x54, 0x54, 0x6d),
    };

    /// ROSE PINE — the family's "Rose Pine" theme: the page the
    /// base, the panel and stripe the darker face the family
    /// publishes no official shade for (crafted between), the
    /// backdrops the pine/foam/gold/love bodies, the brand the
    /// family's namesake rose.
    pub(crate) const ROSE_PINE: Palette = Palette {
        page: Color::Rgb(0x19, 0x17, 0x24),
        panel: Color::Rgb(0x14, 0x12, 0x19),
        panel_stripe: Color::Rgb(0x16, 0x14, 0x1f),
        ramp: [
            Color::Rgb(0xe0, 0xd3, 0xf2),
            Color::Rgb(0xc4, 0xa7, 0xe7),
            Color::Rgb(0xa5, 0x85, 0xcf),
            Color::Rgb(0x8a, 0x68, 0xb5),
            Color::Rgb(0x6d, 0x4f, 0x95),
            Color::Rgb(0x4f, 0x39, 0x70),
        ],
        desync_magenta: Color::Rgb(0xeb, 0x6f, 0x92),
        desync_cyan: Color::Rgb(0x9c, 0xcf, 0xd8),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Yellow,
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x31, 0x74, 0x8f),
        working_backdrop: Color::Rgb(0x9c, 0xcf, 0xd8),
        degraded_backdrop: Color::Rgb(0xf6, 0xc1, 0x77),
        crashed_backdrop: Color::Rgb(0xeb, 0x6f, 0x92),
        warn: Color::Yellow,
        error: Color::Red,
        key: Color::White,
        pin: Color::Blue,
        caret: Color::Yellow,
        dim_text: Color::Rgb(0x6e, 0x6a, 0x86),
        brand: Color::Rgb(0xeb, 0xbc, 0xba),
        necro_light: Color::Rgb(0xc4, 0xa7, 0xe7),
        necro_deep: Color::Rgb(0x4f, 0x39, 0x70),
        skull_light: Color::Rgb(0xe0, 0xde, 0xf4),
        skull_deep: Color::Rgb(0x90, 0x8c, 0xaa),
        proc_light: Color::Rgb(0xb0, 0xad, 0xc2),
        proc_deep: Color::Rgb(0x40, 0x3d, 0x52),
    };

    /// EVERFOREST DARK — the family's "Everforest Dark Med" theme:
    /// the page the medium background, the panel and stripe the
    /// darker face crafted between, the backdrops the soft accents'
    /// RGB, the brand the family's green.
    pub(crate) const EVERFOREST_DARK: Palette = Palette {
        page: Color::Rgb(0x23, 0x2a, 0x2e),
        panel: Color::Rgb(0x1b, 0x22, 0x26),
        panel_stripe: Color::Rgb(0x1e, 0x25, 0x29),
        ramp: [
            Color::Rgb(0xe8, 0xd3, 0xdf),
            Color::Rgb(0xd6, 0x99, 0xb6),
            Color::Rgb(0xb8, 0x7d, 0x99),
            Color::Rgb(0x9c, 0x64, 0x80),
            Color::Rgb(0x7d, 0x4d, 0x66),
            Color::Rgb(0x5e, 0x39, 0x4d),
        ],
        desync_magenta: Color::Rgb(0xd6, 0x99, 0xb6),
        desync_cyan: Color::Rgb(0x83, 0xc0, 0x92),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Yellow,
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0xa7, 0xc0, 0x80),
        working_backdrop: Color::Rgb(0x83, 0xc0, 0x92),
        degraded_backdrop: Color::Rgb(0xdb, 0xbc, 0x7f),
        crashed_backdrop: Color::Rgb(0xe6, 0x7e, 0x80),
        warn: Color::Yellow,
        error: Color::Red,
        key: Color::White,
        pin: Color::Blue,
        caret: Color::Yellow,
        dim_text: Color::Rgb(0x7a, 0x84, 0x78),
        brand: Color::Rgb(0xa7, 0xc0, 0x80),
        necro_light: Color::Rgb(0xd6, 0x99, 0xb6),
        necro_deep: Color::Rgb(0x5e, 0x39, 0x4d),
        skull_light: Color::Rgb(0xd3, 0xc6, 0xaa),
        skull_deep: Color::Rgb(0x5f, 0x66, 0x5e),
        proc_light: Color::Rgb(0xa6, 0xb0, 0xa0),
        proc_deep: Color::Rgb(0x47, 0x52, 0x58),
    };

    /// ONE DARK — the family's "One Half Dark" theme: the page the
    /// atom-grey body, the panel the scheme's darker face, the
    /// stripe crafted between, the backdrops the accents' RGB, the
    /// brand the signature blue.
    pub(crate) const ONE_DARK: Palette = Palette {
        page: Color::Rgb(0x28, 0x2c, 0x34),
        panel: Color::Rgb(0x21, 0x25, 0x2b),
        panel_stripe: Color::Rgb(0x24, 0x29, 0x33),
        ramp: [
            Color::Rgb(0xe0, 0xcd, 0xf0),
            Color::Rgb(0xc6, 0x78, 0xdd),
            Color::Rgb(0xa8, 0x56, 0xc2),
            Color::Rgb(0x8a, 0x41, 0xa3),
            Color::Rgb(0x6d, 0x2f, 0x85),
            Color::Rgb(0x4e, 0x1f, 0x63),
        ],
        desync_magenta: Color::Rgb(0xc6, 0x78, 0xdd),
        desync_cyan: Color::Rgb(0x56, 0xb6, 0xc2),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Yellow,
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x98, 0xc3, 0x79),
        working_backdrop: Color::Rgb(0x56, 0xb6, 0xc2),
        degraded_backdrop: Color::Rgb(0xe5, 0xc0, 0x7b),
        crashed_backdrop: Color::Rgb(0xe0, 0x6c, 0x75),
        warn: Color::Yellow,
        error: Color::Red,
        key: Color::White,
        pin: Color::Blue,
        caret: Color::Yellow,
        dim_text: Color::Rgb(0x5d, 0x67, 0x7a),
        brand: Color::Rgb(0x61, 0xaf, 0xef),
        necro_light: Color::Rgb(0xc6, 0x78, 0xdd),
        necro_deep: Color::Rgb(0x45, 0x3e, 0x6e),
        skull_light: Color::Rgb(0xdc, 0xdf, 0xe4),
        skull_deep: Color::Rgb(0x76, 0x7e, 0x8c),
        proc_light: Color::Rgb(0xab, 0xb2, 0xbf),
        proc_deep: Color::Rgb(0x3e, 0x44, 0x51),
    };

    /// THE LIGHT SEAT — the family's light cut, hand-turned from the
    /// same voices: Dracula's own foreground as the wash, the
    /// surfaces the purple-leaning light greys ordered the same
    /// way, the accents the ANSI slots where the wash can carry
    /// them and re-cut where it cannot (the key's ink the dark
    /// seat's own wash, the yellow family a deepened gold — yellow
    /// on a light wash is a whisper), the brand the family purple
    /// deep enough to read. The logo ramps re-cut to inks that read
    /// on the light field.
    pub(crate) const DRACULAR_LIGHT: Palette = Palette {
        page: Color::Rgb(0xf8, 0xf8, 0xf2),
        panel: Color::Rgb(0xe2, 0xe2, 0xdc),
        panel_stripe: Color::Rgb(0xef, 0xef, 0xe8),
        ramp: [
            Color::Rgb(0xf2, 0xec, 0xff),
            Color::Rgb(0xdc, 0xc8, 0xff),
            Color::Rgb(0x9f, 0x79, 0xf2),
            Color::Rgb(0x6c, 0x39, 0x92),
            Color::Rgb(0x52, 0x2b, 0x77),
            Color::Rgb(0x3a, 0x1d, 0x56),
        ],
        desync_magenta: Color::Rgb(0xff, 0x79, 0xc6),
        desync_cyan: Color::Rgb(0x8b, 0xe9, 0xfd),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Rgb(0xb5, 0x89, 0x00),
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x50, 0xfa, 0x7b),
        working_backdrop: Color::Rgb(0x8b, 0xe9, 0xfd),
        degraded_backdrop: Color::Rgb(0xf1, 0xfa, 0x8c),
        crashed_backdrop: Color::Rgb(0xff, 0x55, 0x55),
        warn: Color::Rgb(0xb5, 0x89, 0x00),
        error: Color::Red,
        key: Color::Rgb(0x28, 0x2a, 0x36),
        pin: Color::Blue,
        caret: Color::Rgb(0xb5, 0x89, 0x00),
        dim_text: Color::Rgb(0x5b, 0x66, 0x90),
        // The ramp's fourth step — the brand voice, deep enough to
        // read on the light wash.
        brand: Color::Rgb(0x6c, 0x39, 0x92),
        necro_light: Color::Rgb(0x8b, 0x7f, 0xc7),
        necro_deep: Color::Rgb(0x3b, 0x35, 0x68),
        skull_light: Color::Rgb(0xa8, 0x98, 0x78),
        skull_deep: Color::Rgb(0x55, 0x48, 0x3a),
        proc_light: Color::Rgb(0x8a, 0x8f, 0xa0),
        proc_deep: Color::Rgb(0x3a, 0x3e, 0x4c),
    };

    /// GRUVBOX LIGHT — the family's "Gruvbox Light" theme: the
    /// surfaces the published light ramp (the panel bg1, the stripe
    /// bg0-s), the backdrops the light face's own deep accents, the
    /// yellow family the deep gold, the key's ink the dark seat's
    /// wash, the brand the deep purple.
    pub(crate) const GRUVBOX_LIGHT: Palette = Palette {
        page: Color::Rgb(0xfb, 0xf1, 0xc7),
        panel: Color::Rgb(0xeb, 0xdb, 0xb2),
        panel_stripe: Color::Rgb(0xf2, 0xe5, 0xbc),
        ramp: [
            Color::Rgb(0xe7, 0xd3, 0xde),
            Color::Rgb(0xb1, 0x62, 0x86),
            Color::Rgb(0x8f, 0x3f, 0x71),
            Color::Rgb(0x73, 0x32, 0x5a),
            Color::Rgb(0x56, 0x24, 0x44),
            Color::Rgb(0x3a, 0x17, 0x30),
        ],
        desync_magenta: Color::Rgb(0xb1, 0x62, 0x86),
        desync_cyan: Color::Rgb(0x68, 0x9d, 0x6a),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Rgb(0xb5, 0x76, 0x14),
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x79, 0x74, 0x0e),
        working_backdrop: Color::Rgb(0x42, 0x7b, 0x58),
        degraded_backdrop: Color::Rgb(0xb5, 0x76, 0x14),
        crashed_backdrop: Color::Rgb(0x9d, 0x00, 0x06),
        warn: Color::Rgb(0xb5, 0x76, 0x14),
        error: Color::Red,
        key: Color::Rgb(0x28, 0x28, 0x28),
        pin: Color::Blue,
        caret: Color::Rgb(0xb5, 0x76, 0x14),
        dim_text: Color::Rgb(0x7c, 0x6f, 0x64),
        brand: Color::Rgb(0x8f, 0x3f, 0x71),
        necro_light: Color::Rgb(0xb1, 0x62, 0x86),
        necro_deep: Color::Rgb(0x56, 0x24, 0x44),
        skull_light: Color::Rgb(0xa8, 0x99, 0x84),
        skull_deep: Color::Rgb(0x6f, 0x66, 0x59),
        proc_light: Color::Rgb(0x92, 0x83, 0x74),
        proc_deep: Color::Rgb(0x5f, 0x56, 0x4b),
    };

    /// SOLARIZED LIGHT — the family's "iTerm2 Solarized Light"
    /// theme: the surfaces the published base ramp (the panel base2,
    /// the stripe crafted between it and base3), the backdrops the
    /// canonical accents' RGB, the yellow family the official deep
    /// gold, the key's ink base03, the brand the signature blue.
    pub(crate) const SOLARIZED_LIGHT: Palette = Palette {
        page: Color::Rgb(0xfd, 0xf6, 0xe3),
        panel: Color::Rgb(0xee, 0xe8, 0xd5),
        panel_stripe: Color::Rgb(0xf4, 0xed, 0xdb),
        ramp: [
            Color::Rgb(0xd9, 0xd5, 0xef),
            Color::Rgb(0xb0, 0xb2, 0xe5),
            Color::Rgb(0x6c, 0x71, 0xc4),
            Color::Rgb(0x56, 0x59, 0xa4),
            Color::Rgb(0x41, 0x43, 0x83),
            Color::Rgb(0x2e, 0x2f, 0x5e),
        ],
        desync_magenta: Color::Rgb(0xd3, 0x36, 0x82),
        desync_cyan: Color::Rgb(0x2a, 0xa1, 0x98),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Rgb(0xb5, 0x89, 0x00),
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x85, 0x99, 0x00),
        working_backdrop: Color::Rgb(0x2a, 0xa1, 0x98),
        degraded_backdrop: Color::Rgb(0xb5, 0x89, 0x00),
        crashed_backdrop: Color::Rgb(0xdc, 0x32, 0x2f),
        warn: Color::Rgb(0xb5, 0x89, 0x00),
        error: Color::Red,
        key: Color::Rgb(0x00, 0x2b, 0x36),
        pin: Color::Blue,
        caret: Color::Rgb(0xb5, 0x89, 0x00),
        dim_text: Color::Rgb(0x93, 0xa1, 0xa1),
        brand: Color::Rgb(0x26, 0x8b, 0xd2),
        necro_light: Color::Rgb(0xb0, 0xb2, 0xe5),
        necro_deep: Color::Rgb(0x41, 0x43, 0x83),
        skull_light: Color::Rgb(0x83, 0x94, 0x96),
        skull_deep: Color::Rgb(0x47, 0x54, 0x5e),
        proc_light: Color::Rgb(0x65, 0x7b, 0x83),
        proc_deep: Color::Rgb(0x07, 0x36, 0x42),
    };

    /// CATPPUCCIN LATTE — the family's "Catppuccin Latte" theme:
    /// the surfaces the published crust/mantle/base ramp, the
    /// backdrops the pastel accents' RGB, the key's ink mocha's
    /// base, the brand the mauve.
    pub(crate) const CATPPUCCIN_LATTE: Palette = Palette {
        page: Color::Rgb(0xef, 0xf1, 0xf5),
        panel: Color::Rgb(0xdc, 0xe0, 0xe8),
        panel_stripe: Color::Rgb(0xe6, 0xe9, 0xef),
        ramp: [
            Color::Rgb(0xe3, 0xd7, 0xf7),
            Color::Rgb(0xb8, 0x96, 0xf0),
            Color::Rgb(0x88, 0x39, 0xef),
            Color::Rgb(0x6d, 0x2c, 0xc2),
            Color::Rgb(0x52, 0x21, 0x8f),
            Color::Rgb(0x38, 0x16, 0x5e),
        ],
        desync_magenta: Color::Rgb(0xea, 0x76, 0xcb),
        desync_cyan: Color::Rgb(0x17, 0x92, 0x99),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Rgb(0xdf, 0x8e, 0x1d),
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x40, 0xa0, 0x2b),
        working_backdrop: Color::Rgb(0x17, 0x92, 0x99),
        degraded_backdrop: Color::Rgb(0xdf, 0x8e, 0x1d),
        crashed_backdrop: Color::Rgb(0xd2, 0x0f, 0x39),
        warn: Color::Rgb(0xdf, 0x8e, 0x1d),
        error: Color::Red,
        key: Color::Rgb(0x1e, 0x1e, 0x2e),
        pin: Color::Blue,
        caret: Color::Rgb(0xdf, 0x8e, 0x1d),
        dim_text: Color::Rgb(0x8c, 0x8f, 0xa1),
        brand: Color::Rgb(0x88, 0x39, 0xef),
        necro_light: Color::Rgb(0xb8, 0x96, 0xf0),
        necro_deep: Color::Rgb(0x38, 0x16, 0x5e),
        skull_light: Color::Rgb(0xdc, 0x8a, 0x78),
        skull_deep: Color::Rgb(0x8f, 0x56, 0x47),
        proc_light: Color::Rgb(0x7c, 0x7f, 0x93),
        proc_deep: Color::Rgb(0x4c, 0x4f, 0x69),
    };

    /// ROSE PINE DAWN — the family's "Rose Pine Dawn" theme: the
    /// panel the theme's own overlay shade, the stripe crafted
    /// between, the backdrops the dawn bodies (the pine the green
    /// voice), the yellow family the dawn gold, the key's ink the
    /// main theme's base, the brand the namesake rose.
    pub(crate) const ROSE_PINE_DAWN: Palette = Palette {
        page: Color::Rgb(0xfa, 0xf4, 0xed),
        panel: Color::Rgb(0xf2, 0xe9, 0xe1),
        panel_stripe: Color::Rgb(0xf6, 0xed, 0xe2),
        ramp: [
            Color::Rgb(0xd9, 0xcd, 0xe2),
            Color::Rgb(0xb9, 0x9f, 0xc9),
            Color::Rgb(0x90, 0x7a, 0xa9),
            Color::Rgb(0x74, 0x60, 0x8c),
            Color::Rgb(0x5a, 0x4a, 0x6e),
            Color::Rgb(0x40, 0x35, 0x51),
        ],
        desync_magenta: Color::Rgb(0xb4, 0x63, 0x7a),
        desync_cyan: Color::Rgb(0x56, 0x94, 0x9f),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Rgb(0xea, 0x9d, 0x34),
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x28, 0x69, 0x83),
        working_backdrop: Color::Rgb(0x56, 0x94, 0x9f),
        degraded_backdrop: Color::Rgb(0xea, 0x9d, 0x34),
        crashed_backdrop: Color::Rgb(0xb4, 0x63, 0x7a),
        warn: Color::Rgb(0xea, 0x9d, 0x34),
        error: Color::Red,
        key: Color::Rgb(0x19, 0x17, 0x24),
        pin: Color::Blue,
        caret: Color::Rgb(0xea, 0x9d, 0x34),
        dim_text: Color::Rgb(0x98, 0x93, 0xa5),
        brand: Color::Rgb(0xd7, 0x82, 0x7e),
        necro_light: Color::Rgb(0xb9, 0x9f, 0xc9),
        necro_deep: Color::Rgb(0x40, 0x35, 0x51),
        skull_light: Color::Rgb(0xa8, 0x9a, 0x8c),
        skull_deep: Color::Rgb(0x6a, 0x5f, 0x52),
        proc_light: Color::Rgb(0x79, 0x75, 0x93),
        proc_deep: Color::Rgb(0x4f, 0x4b, 0x6b),
    };

    /// EVERFOREST LIGHT — the family's "Everforest Light Med"
    /// theme: the page the medium cream, the panel and stripe the
    /// darker face crafted between, the backdrops the light face's
    /// bright accents, the yellow family the amber, the key's ink
    /// the dark seat's background, the brand the green.
    pub(crate) const EVERFOREST_LIGHT: Palette = Palette {
        page: Color::Rgb(0xef, 0xeb, 0xd4),
        panel: Color::Rgb(0xdd, 0xd8, 0xc0),
        panel_stripe: Color::Rgb(0xe5, 0xe0, 0xca),
        ramp: [
            Color::Rgb(0xe0, 0xcc, 0xd8),
            Color::Rgb(0xb8, 0x7d, 0x99),
            Color::Rgb(0x9c, 0x64, 0x80),
            Color::Rgb(0x7d, 0x4d, 0x66),
            Color::Rgb(0x61, 0x3c, 0x4f),
            Color::Rgb(0x45, 0x2a, 0x38),
        ],
        desync_magenta: Color::Rgb(0xd6, 0x99, 0xb6),
        desync_cyan: Color::Rgb(0x83, 0xc0, 0x92),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Rgb(0xdf, 0xa0, 0x00),
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x8d, 0xa1, 0x01),
        working_backdrop: Color::Rgb(0x35, 0xa7, 0x7c),
        degraded_backdrop: Color::Rgb(0xdf, 0xa0, 0x00),
        crashed_backdrop: Color::Rgb(0xf8, 0x55, 0x52),
        warn: Color::Rgb(0xdf, 0xa0, 0x00),
        error: Color::Red,
        key: Color::Rgb(0x23, 0x2a, 0x2e),
        pin: Color::Blue,
        caret: Color::Rgb(0xdf, 0xa0, 0x00),
        dim_text: Color::Rgb(0x7a, 0x84, 0x78),
        brand: Color::Rgb(0x8d, 0xa1, 0x01),
        necro_light: Color::Rgb(0xb8, 0x7d, 0x99),
        necro_deep: Color::Rgb(0x45, 0x2a, 0x38),
        skull_light: Color::Rgb(0x7f, 0x85, 0x78),
        skull_deep: Color::Rgb(0x56, 0x5e, 0x52),
        proc_light: Color::Rgb(0x5c, 0x6a, 0x72),
        proc_deep: Color::Rgb(0x3d, 0x4a, 0x50),
    };

    /// ONE LIGHT — the family's "One Half Light" theme: the page
    /// the paper body, the panel and stripe the darker greys
    /// crafted between, the backdrops the deep accents' RGB, the
    /// yellow family the deep gold, the key's ink the dark seat's
    /// body, the brand the blue.
    pub(crate) const ONE_LIGHT: Palette = Palette {
        page: Color::Rgb(0xfa, 0xfa, 0xfa),
        panel: Color::Rgb(0xe4, 0xe6, 0xea),
        panel_stripe: Color::Rgb(0xef, 0xf0, 0xf2),
        ramp: [
            Color::Rgb(0xe0, 0xd2, 0xea),
            Color::Rgb(0xa6, 0x26, 0xa4),
            Color::Rgb(0x86, 0x1e, 0x84),
            Color::Rgb(0x6b, 0x18, 0x69),
            Color::Rgb(0x51, 0x12, 0x4f),
            Color::Rgb(0x39, 0x0d, 0x38),
        ],
        desync_magenta: Color::Rgb(0xa6, 0x26, 0xa4),
        desync_cyan: Color::Rgb(0x09, 0x97, 0xb3),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Rgb(0xc1, 0x84, 0x01),
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x50, 0xa1, 0x4f),
        working_backdrop: Color::Rgb(0x09, 0x97, 0xb3),
        degraded_backdrop: Color::Rgb(0xc1, 0x84, 0x01),
        crashed_backdrop: Color::Rgb(0xe4, 0x56, 0x49),
        warn: Color::Rgb(0xc1, 0x84, 0x01),
        error: Color::Red,
        key: Color::Rgb(0x28, 0x2c, 0x34),
        pin: Color::Blue,
        caret: Color::Rgb(0xc1, 0x84, 0x01),
        dim_text: Color::Rgb(0x9d, 0x9d, 0x9d),
        brand: Color::Rgb(0x01, 0x84, 0xbc),
        necro_light: Color::Rgb(0xa6, 0x26, 0xa4),
        necro_deep: Color::Rgb(0x39, 0x0d, 0x38),
        skull_light: Color::Rgb(0x9a, 0x9b, 0x9f),
        skull_deep: Color::Rgb(0x5c, 0x5d, 0x63),
        proc_light: Color::Rgb(0x8e, 0x90, 0x96),
        proc_deep: Color::Rgb(0x4f, 0x52, 0x5e),
    };

    /// FLEXOKI LIGHT — the family's "Flexoki Light" theme: the page
    /// the paper, the panel and stripe the published grey ramp's
    /// darker shades, the backdrops the deep accents' RGB, the
    /// yellow family the tuned amber, the key's ink the dark
    /// scheme's own black, the brand the magenta.
    pub(crate) const FLEXOKI_LIGHT: Palette = Palette {
        page: Color::Rgb(0xff, 0xfc, 0xf0),
        panel: Color::Rgb(0xe6, 0xe4, 0xd9),
        panel_stripe: Color::Rgb(0xf2, 0xf0, 0xe5),
        ramp: [
            Color::Rgb(0xe3, 0xce, 0xdb),
            Color::Rgb(0xce, 0x5d, 0x97),
            Color::Rgb(0xa0, 0x2f, 0x6f),
            Color::Rgb(0x83, 0x25, 0x58),
            Color::Rgb(0x66, 0x1c, 0x44),
            Color::Rgb(0x49, 0x13, 0x30),
        ],
        desync_magenta: Color::Rgb(0xce, 0x5d, 0x97),
        desync_cyan: Color::Rgb(0x3a, 0xa9, 0x9f),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Rgb(0xad, 0x83, 0x01),
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x87, 0x9a, 0x39),
        working_backdrop: Color::Rgb(0x3a, 0xa9, 0x9f),
        degraded_backdrop: Color::Rgb(0xd0, 0xa2, 0x15),
        crashed_backdrop: Color::Rgb(0xd1, 0x4d, 0x41),
        warn: Color::Rgb(0xad, 0x83, 0x01),
        error: Color::Red,
        key: Color::Rgb(0x10, 0x0f, 0x0f),
        pin: Color::Blue,
        caret: Color::Rgb(0xad, 0x83, 0x01),
        dim_text: Color::Rgb(0x6f, 0x6e, 0x69),
        brand: Color::Rgb(0xa0, 0x2f, 0x6f),
        necro_light: Color::Rgb(0xce, 0x5d, 0x97),
        necro_deep: Color::Rgb(0x49, 0x13, 0x30),
        skull_light: Color::Rgb(0x94, 0x8f, 0x80),
        skull_deep: Color::Rgb(0x56, 0x53, 0x4a),
        proc_light: Color::Rgb(0x82, 0x7f, 0x72),
        proc_deep: Color::Rgb(0x34, 0x32, 0x2c),
    };

    /// GITHUB LIGHT — the family's "GitHub Light Default" theme:
    /// the page the white canvas, the panel the canvas-subtle grey,
    /// the stripe crafted between, the backdrops the deep accents'
    /// RGB, the yellow family the theme's own dark-gold voice, the
    /// key's ink the dark scheme's canvas, the brand the signature
    /// blue.
    pub(crate) const GITHUB_LIGHT: Palette = Palette {
        page: Color::Rgb(0xff, 0xff, 0xff),
        panel: Color::Rgb(0xef, 0xf2, 0xf5),
        panel_stripe: Color::Rgb(0xf5, 0xf7, 0xfa),
        ramp: [
            Color::Rgb(0xd9, 0xd0, 0xea),
            Color::Rgb(0xa4, 0x75, 0xf9),
            Color::Rgb(0x82, 0x50, 0xdf),
            Color::Rgb(0x6a, 0x3f, 0xc0),
            Color::Rgb(0x52, 0x30, 0x9a),
            Color::Rgb(0x3b, 0x21, 0x70),
        ],
        desync_magenta: Color::Rgb(0xa4, 0x75, 0xf9),
        desync_cyan: Color::Rgb(0x31, 0x92, 0xaa),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Rgb(0x63, 0x3c, 0x01),
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x1a, 0x7f, 0x37),
        working_backdrop: Color::Rgb(0x31, 0x92, 0xaa),
        degraded_backdrop: Color::Rgb(0x63, 0x3c, 0x01),
        crashed_backdrop: Color::Rgb(0xa4, 0x0e, 0x26),
        warn: Color::Rgb(0x63, 0x3c, 0x01),
        error: Color::Red,
        key: Color::Rgb(0x0d, 0x11, 0x17),
        pin: Color::Blue,
        caret: Color::Rgb(0x63, 0x3c, 0x01),
        dim_text: Color::Rgb(0x59, 0x63, 0x6e),
        brand: Color::Rgb(0x09, 0x69, 0xda),
        necro_light: Color::Rgb(0xa4, 0x75, 0xf9),
        necro_deep: Color::Rgb(0x3b, 0x21, 0x70),
        skull_light: Color::Rgb(0x76, 0x7c, 0x85),
        skull_deep: Color::Rgb(0x4b, 0x51, 0x5a),
        proc_light: Color::Rgb(0x6e, 0x77, 0x81),
        proc_deep: Color::Rgb(0x24, 0x29, 0x2f),
    };
}
