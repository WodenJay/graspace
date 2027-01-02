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
    pub const CONTROL: f32 = 13.;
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
    pub(super) ended: u32,
    pub(super) done: u32,
    pub(super) chart: u32,
    pub(super) lanes: [u32; 6],
    pub(super) ready: u32,
    pub(super) danger: u32,
    pub(super) menu_highlight: u32,
}

pub(super) fn luminance(color: u32) -> f64 {
    let channel = |shift: u32| {
        let s = f64::from((color >> shift) & 255) / 255.;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

impl Colors {
    pub fn syntax(self) -> [u32; 6] {
        use gpui_kit::rgb;
        // The kit draws changed rows with the success/danger color at 12%.
        let tint = |color| u32::from(rgb(self.pane).blend(rgb(color).opacity(0.12))) >> 8;
        let backgrounds = [self.pane, tint(self.ready), tint(self.danger)];
        self.lanes.map(|accent| self.readable(accent, &backgrounds))
    }

    pub fn file_status(self) -> [u32; 2] {
        use gpui_kit::{rgb, rgba};
        let hover = |bg| u32::from(rgb(bg).blend(rgba(self.hover))) >> 8;
        [self.lanes[1], self.lanes[2]].map(|accent| {
            self.readable(
                accent,
                &[
                    self.side,
                    self.selected,
                    hover(self.side),
                    hover(self.selected),
                ],
            )
        })
    }

    fn readable(self, accent: u32, backgrounds: &[u32]) -> u32 {
        use gpui_kit::rgb;
        // Graph strokes need only 3:1. Keep the hue, but move text toward ink until AA.
        for step in 0..10 {
            let tint = u32::from(rgb(accent).blend(rgb(self.ink).opacity(step as f32 / 10.))) >> 8;
            let fg = luminance(tint);
            if backgrounds.iter().all(|&color| {
                let bg = luminance(color);
                (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05) >= 4.5
            }) {
                return tint;
            }
        }
        self.ink
    }

    pub fn usage_scale(self) -> [u32; 5] {
        use gpui_kit::rgb;
        // Start above 3:1 against both the canvas and the empty cells.
        let tint = |amount| u32::from(rgb(self.chart).blend(rgb(self.ink).opacity(amount))) >> 8;
        [self.edge, self.chart, tint(0.22), tint(0.44), tint(0.66)]
    }

    pub fn for_theme(theme: Theme) -> Self {
        let p = theme.palette();
        // Ink mixed toward the canvas, capped at AA against the hovered selection.
        let (secondary, muted, ended) = match theme {
            Theme::Dark => (0xb3b5bb, 0xa0a3ab, 0x818389),
            Theme::Light => (0x50535b, 0x585b64, 0x6d7078),
            Theme::CodeDark => (0xb0b0b0, 0xadadad, 0x878787),
            Theme::CodeLight => (0x5a5a5a, 0x606060, 0x717171),
            Theme::OneDark => (0xaab1be, 0xaab1be, 0x8c93a0),
            Theme::Dracula => (0xd7d7d4, 0xc4c5c3, 0x92928f),
            Theme::TokyoNight => (0xa5aed4, 0x98a0c3, 0x7982a8),
            Theme::Catppuccin => (0xb1b9d4, 0xa0a6c1, 0x7e86a1),
            Theme::Gruvbox => (0xccbe9c, 0xbaae90, 0x9c8e6c),
            Theme::Nord => (0xc4cad5, 0xc4cad5, 0x979da8),
            Theme::GithubDark => (0xc3cad0, 0xa1a7ad, 0x767d83),
            Theme::GithubLight => (0x43464a, 0x606366, 0x6f7276),
        };
        let (done, ready, edge) = match theme {
            Theme::Dark => (0x74a8ff, 0x50ce89, 0x202123),
            Theme::Light => (0x1f66d6, 0x087a45, 0xececef),
            _ => (p.ansi[4], p.ansi[2], p.selected),
        };
        Self {
            lanes: match theme {
                Theme::Dark => [0x74a8ff, 0x50ce89, 0xe7b84a, 0xc397f0, 0xf48fb8, 0x62c7cf],
                Theme::Light => [0x1f66d6, 0x087a45, 0x986600, 0x8330a8, 0xb8326e, 0x0b7480],
                Theme::Gruvbox => [12, 10, 11, 13, 9, 14].map(|i| p.ansi[i]),
                _ => [4, 2, 3, 5, 1, 6].map(|i| p.ansi[i]),
            },
            ink: p.ink,
            secondary,
            muted,
            side: p.side,
            pane: p.pane,
            surface: p.surface,
            selected: p.selected,
            edge,
            ended,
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
