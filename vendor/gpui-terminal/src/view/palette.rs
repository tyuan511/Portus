//! Turning a cell's colour into an RGB value.

use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

use super::TerminalPalette;
use crate::consts::CUBE_LEVELS;

/// A cell colour as `0xRRGGBB`, in `palette`. `is_foreground` picks the
/// default for the scheme-relative names that are not one of the sixteen;
/// everything else - the ANSI colours, the 256-colour palette, true colour -
/// is fixed whichever side of the cell it is on.
pub(crate) fn resolve(color: Color, is_foreground: bool, palette: &TerminalPalette) -> u32 {
    let fallback = if is_foreground {
        palette.foreground
    }
    else {
        palette.background
    };
    match color {
        Color::Spec(Rgb { r, g, b }) => rgb(r, g, b),
        Color::Named(NamedColor::Foreground | NamedColor::BrightForeground) => palette.foreground,
        Color::Named(NamedColor::Background) => palette.background,
        Color::Named(NamedColor::Cursor) => palette.cursor.unwrap_or(palette.foreground),
        Color::Named(NamedColor::DimForeground) => dim_rgb(palette.foreground, palette.background),
        Color::Named(dim) if dim_ansi_index(dim).is_some() => {
            let idx = dim_ansi_index(dim).expect("checked");
            dim_rgb(palette.ansi[idx], palette.background)
        }
        Color::Named(named) => ansi_index(named).map_or(fallback, |index| palette.ansi[index]),
        Color::Indexed(index) => indexed(index, palette),
    }
}

/// Blends `fg` 55% toward `bg` 45% per channel so SGR DIM (faint) text stays
/// legible on both dark and light themes.
pub(crate) fn dim_rgb(fg: u32, bg: u32) -> u32 {
    let blend = |shift: u32| -> u32 {
        let f = (fg >> shift) & 0xff;
        let b = (bg >> shift) & 0xff;
        ((f * 55 + b * 45 + 50) / 100) & 0xff
    };
    (blend(16) << 16) | (blend(8) << 8) | blend(0)
}

fn dim_ansi_index(color: NamedColor) -> Option<usize> {
    match color {
        NamedColor::DimBlack => Some(0),
        NamedColor::DimRed => Some(1),
        NamedColor::DimGreen => Some(2),
        NamedColor::DimYellow => Some(3),
        NamedColor::DimBlue => Some(4),
        NamedColor::DimMagenta => Some(5),
        NamedColor::DimCyan => Some(6),
        NamedColor::DimWhite => Some(7),
        _ => None,
    }
}

fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}

/// Where a named colour sits in the sixteen, if it is one of them.
fn ansi_index(color: NamedColor) -> Option<usize> {
    let index = color as usize;
    (index < 16).then_some(index)
}

/// The xterm 256-colour palette: 0-15 are `palette`'s sixteen, 16-231 a
/// 6x6x6 colour cube, 232-255 a grey ramp.
fn indexed(index: u8, palette: &TerminalPalette) -> u32 {
    match index {
        0..=15 => palette.ansi[usize::from(index)],
        16..=231 => {
            let cube = index - 16;
            rgb(CUBE_LEVELS[usize::from(cube / 36)],
                CUBE_LEVELS[usize::from((cube / 6) % 6)],
                CUBE_LEVELS[usize::from(cube % 6)])
        }
        232..=255 => {
            let level = 8 + (index - 232) * 10;
            rgb(level, level, level)
        }
    }
}

/// Resolves a terminal color index (as passed in `Event::ColorRequest`) into
/// an RGB triplet for OSC 10/11/12/4 queries.
pub(crate) fn rgb_for_index(index: usize, palette: &TerminalPalette) -> Rgb {
    let hex = match index {
        0..=255 => indexed(index as u8, palette),
        256 => palette.foreground,
        257 => palette.background,
        258 => palette.cursor.unwrap_or(palette.foreground),
        _ => palette.foreground,
    };
    Rgb { r: ((hex >> 16) & 0xff) as u8,
          g: ((hex >> 8) & 0xff) as u8,
          b: (hex & 0xff) as u8, }
}

#[cfg(test)]
mod tests;
