//! Shared canvas, chrome surfaces and ANSI slots 0–15.
//! Where upstream publishes only swatches, matching roles reuse those swatches.
use crate::Theme;

#[derive(Clone, Copy)]
pub struct Palette {
    pub ink: u32,
    pub pane: u32,
    pub side: u32,
    pub surface: u32,
    pub selected: u32,
    pub ansi: [u32; 16],
}

impl Theme {
    pub fn palette(self) -> Palette {
        match self {
            // Graspace: original chrome and Ghostty-inspired ANSI colors.
            Self::Dark => Palette {
                ink: 0xededef,
                pane: 0x111214,
                side: 0x1a1b1e,
                surface: 0x232528,
                selected: 0x2b2c2e,
                ansi: [
                    0x1d1f21, 0xcc6666, 0xb5bd68, 0xf0c674, 0x81a2be, 0xb294bb, 0x8abeb7, 0xc5c8c6,
                    0x666666, 0xd54e53, 0xb9ca4a, 0xe7c547, 0x7aa6da, 0xc397d8, 0x70c0b1, 0xeaeaea,
                ],
            },

            Self::Light => Palette {
                ink: 0x1b1c1f,
                pane: 0xffffff,
                side: 0xf5f5f7,
                surface: 0xffffff,
                selected: 0xe5e5e8,
                ansi: [
                    0x1b1c1f, 0xb42318, 0x167141, 0x906000, 0x1f66d6, 0x8330a8, 0x006e79, 0x676b73,
                    0x50535b, 0xcf372b, 0x1f7a46, 0x986600, 0x2357ac, 0x9847b3, 0x157886, 0x70747a,
                ],
            },
            // https://github.com/microsoft/vscode/tree/main/extensions/theme-defaults/themes (Modern) and src/vs/workbench/contrib/terminal/common/terminalColorRegistry.ts
            Self::CodeDark => Palette {
                ink: 0xcccccc,
                pane: 0x1f1f1f,
                side: 0x181818,
                surface: 0x252526,
                selected: 0x37373d,
                ansi: [
                    0x000000, 0xcd3131, 0x0dbc79, 0xe5e510, 0x2472c8, 0xbc3fbc, 0x11a8cd, 0xe5e5e5,
                    0x666666, 0xf14c4c, 0x23d18b, 0xf5f543, 0x3b8eea, 0xd670d6, 0x29b8db, 0xe5e5e5,
                ],
            },

            Self::CodeLight => Palette {
                ink: 0x3b3b3b,
                pane: 0xffffff,
                side: 0xf8f8f8,
                surface: 0xffffff,
                selected: 0xe8e8e8,
                ansi: [
                    0x000000, 0xcd3131, 0x107c10, 0x949800, 0x0451a5, 0xbc05bc, 0x0598bc, 0x555555,
                    0x666666, 0xf14c4c, 0x14ce14, 0xb5ba00, 0x3b8eea, 0xd670d6, 0x29b8db, 0xa5a5a5,
                ],
            },
            // https://github.com/atom/one-dark-syntax/blob/master/styles/colors.less and atom/one-dark-ui
            Self::OneDark => Palette {
                ink: 0xabb2bf,
                pane: 0x282c34,
                side: 0x21252b,
                surface: 0x2c313a,
                selected: 0x353b45,
                ansi: [
                    0x282c34, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xabb2bf,
                    0x5c6370, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xffffff,
                ],
            },
            // https://github.com/dracula/kitty/blob/master/dracula.conf
            Self::Dracula => Palette {
                ink: 0xf8f8f2,
                pane: 0x282a36,
                side: 0x21222c,
                surface: 0x343746,
                selected: 0x44475a,
                ansi: [
                    0x21222c, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xf8f8f2,
                    0x6272a4, 0xff6e6e, 0x69ff94, 0xffffa5, 0xd6acff, 0xff92df, 0xa4ffff, 0xffffff,
                ],
            },
            // https://github.com/folke/tokyonight.nvim/blob/main/extras/kitty/tokyonight_night.conf
            Self::TokyoNight => Palette {
                ink: 0xc0caf5,
                pane: 0x1a1b26,
                side: 0x16161e,
                surface: 0x1f2335,
                selected: 0x292e42,
                ansi: [
                    0x15161e, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6,
                    0x414868, 0xff899d, 0x9fe044, 0xfaba4a, 0x8db0ff, 0xc7a9ff, 0xa4daff, 0xc0caf5,
                ],
            },
            // https://github.com/catppuccin/palette/blob/main/palette.json (Mocha)
            Self::Catppuccin => Palette {
                ink: 0xcdd6f4,
                pane: 0x1e1e2e,
                side: 0x181825,
                surface: 0x313244,
                selected: 0x313244,
                ansi: [
                    0x45475a, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xa6adc8,
                    0x585b70, 0xf37799, 0x89d88b, 0xebd391, 0x74a8fc, 0xf2aede, 0x6bd7ca, 0xbac2de,
                ],
            },
            // https://github.com/morhetz/gruvbox (dark, medium)
            Self::Gruvbox => Palette {
                ink: 0xebdbb2,
                pane: 0x282828,
                side: 0x1d2021,
                surface: 0x32302f,
                selected: 0x3c3836,
                ansi: [
                    0x282828, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0xa89984,
                    0x928374, 0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xebdbb2,
                ],
            },
            // https://www.nordtheme.com/docs/colors-and-palettes and https://github.com/nordtheme/terminal-app
            Self::Nord => Palette {
                ink: 0xd8dee9,
                pane: 0x2e3440,
                side: 0x2e3440,
                surface: 0x3b4252,
                selected: 0x434c5e,
                ansi: [
                    0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0,
                    0x4c566a, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xeceff4,
                ],
            },
            // https://github.com/primer/primitives (ANSI: @primer/primitives 7.11.0 dist/json/colors/{dark,light}.json)
            Self::GithubDark => Palette {
                ink: 0xe6edf3,
                pane: 0x0d1117,
                side: 0x010409,
                surface: 0x161b22,
                selected: 0x21262d,
                ansi: [
                    0x484f58, 0xff7b72, 0x3fb950, 0xd29922, 0x58a6ff, 0xbc8cff, 0x39c5cf, 0xb1bac4,
                    0x6e7681, 0xffa198, 0x56d364, 0xe3b341, 0x79c0ff, 0xd2a8ff, 0x56d4dd, 0xffffff,
                ],
            },

            Self::GithubLight => Palette {
                ink: 0x1f2328,
                pane: 0xffffff,
                side: 0xf6f8fa,
                surface: 0xffffff,
                selected: 0xeaeef2,
                ansi: [
                    0x24292f, 0xcf222e, 0x116329, 0x4d2d00, 0x0969da, 0x8250df, 0x1b7c83, 0x6e7781,
                    0x57606a, 0xa40e26, 0x1a7f37, 0x633c01, 0x218bff, 0xa475f9, 0x3192aa, 0x8c959f,
                ],
            },
        }
    }
}

impl Palette {
    // Don't wash out program-defined pairs by changing the actual palette.
    pub fn ansi_text(self, index: u8, value: u32) -> u32 {
        match (self.pane, index, value) {
            (0x111214, 0, 0x1d1f21) => 0x80838a,
            (0x111214, 8, 0x666666) => 0x979aa2,
            _ => value,
        }
    }
}
