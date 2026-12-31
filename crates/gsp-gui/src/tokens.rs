//! Chrome roles shared by the desktop, settings and terminal overlays.
use gsp_core::Theme;
use std::time::Duration;

pub mod space {
    pub const HAIRLINE: f32 = 1.;
    pub const TIGHT: f32 = 2.;
    pub const INSET: f32 = 3.;
    pub const XS: f32 = 4.;
    pub const CONTROL_Y: f32 = 5.;
    pub const COMPACT: f32 = 6.;
    pub const SM: f32 = 8.;
    pub const NAV_TOP: f32 = 9.;
    pub const ICON_GAP: f32 = 10.;
    pub const MD: f32 = 12.;
    pub const CHOICE_X: f32 = 13.;
    pub const ACTION_GAP: f32 = 14.;
    pub const LG: f32 = 16.;
    pub const COMPACT_PAGE: f32 = 20.;
    pub const XL: f32 = 24.;
    pub const SECTION: f32 = 32.;
    pub const INDENT: f32 = 38.;
    pub const PAGE_X: f32 = 44.;
    pub const HEADER: f32 = 42.;
    pub const PAGE_Y: f32 = 64.;
    pub const SEARCH_TOP: f32 = 100.;
}
pub mod radius {
    pub const CONTROL: f32 = 7.;
    pub const ROW: f32 = 9.;
    pub const POPOVER: f32 = 14.;
    pub const DIALOG: f32 = 16.;
    pub const PILL: f32 = 16.;
}
pub mod type_size {
    pub const LABEL: f32 = 12.;
    pub const BRAND: f32 = 14.;
    pub const TITLE: f32 = 24.;
    pub const DETAIL: f32 = 12.5;
    pub const BODY: f32 = 13.5;
}
pub const FADE: Duration = Duration::from_millis(130);
pub const GLIDE: Duration = Duration::from_millis(300);
pub const FONT: &str = "Geist";
pub const SCRIM: u32 = 0x00000066;

#[derive(Clone, Copy)]
pub(super) struct Colors {
    pub(super) ink: u32,
    pub(super) secondary: u32,
    pub(super) muted: u32,
    pub(super) side: u32,
    pub(super) pane: u32,
    pub(super) surface: u32,
    pub(super) hover: u32,
    pub(super) selected: u32,
    pub(super) edge: u32,
    pub(super) blocked: u32,
    pub(super) done: u32,
    pub(super) chart: u32,
    pub(super) ready: u32,
    pub(super) danger: u32,
    pub(super) menu_highlight: u32,
}

impl Colors {
    pub fn usage_scale(self) -> [u32; 5] {
        use gpui_kit::rgb;
        // Start above 3:1 against both the canvas and the empty cells.
        let tint = |amount| u32::from(rgb(self.chart).blend(rgb(self.ink).opacity(amount))) >> 8;
        [self.edge, self.chart, tint(0.22), tint(0.44), tint(0.66)]
    }

    pub fn for_theme(theme: Theme) -> Self {
        let p = theme.palette();
        // Ink mixed toward the canvas, capped at AA against the hovered selection.
        let (secondary, muted) = match theme {
            Theme::Dark => (0xb3b5bb, 0xa0a3ab),
            Theme::Light => (0x50535b, 0x585b64),
            Theme::CodeDark => (0xb0b0b0, 0xadadad),
            Theme::CodeLight => (0x5a5a5a, 0x606060),
            Theme::OneDark => (0xaab1be, 0xaab1be),
            Theme::Dracula => (0xd7d7d4, 0xc4c5c3),
            Theme::TokyoNight => (0xa5aed4, 0x98a0c3),
            Theme::Catppuccin => (0xb1b9d4, 0xa0a6c1),
            Theme::Gruvbox => (0xccbe9c, 0xbaae90),
            Theme::Nord => (0xc4cad5, 0xc4cad5),
            Theme::GithubDark => (0xc3cad0, 0xa1a7ad),
            Theme::GithubLight => (0x43464a, 0x606366),
        };
        let (blocked, done, ready, edge) = match theme {
            Theme::Dark => (0xf2b155, 0x74a8ff, 0x50ce89, 0x202123),
            Theme::Light => (0xb26a00, 0x1f66d6, 0x087a45, 0xececef),
            _ => (p.ansi[3], p.ansi[4], p.ansi[2], p.selected),
        };
        Self {
            ink: p.ink,
            secondary,
            muted,
            side: p.side,
            pane: p.pane,
            surface: p.surface,
            selected: p.selected,
            edge,
            blocked,
            done,
            chart: match theme {
                Theme::CodeDark | Theme::Gruvbox => p.ansi[12],
                _ => done,
            },
            ready,
            menu_highlight: match theme {
                Theme::Dark => 0x303235,
                Theme::Catppuccin => p.pane,
                _ => p.selected,
            },
            danger: if theme.light() { 0xad202d } else { 0xff9898 },
            hover: if theme.light() {
                0x1018280a
            } else {
                0xffffff0a
            },
        }
    }
}
