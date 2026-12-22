//! Draws up to three lines of text in a rounded box, with the phone's own fonts.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, VariableFont, point};
use memmap2::Mmap;
use std::{fs::File, sync::OnceLock};

const SIZE: f32 = 40.;
const LINE: f32 = 46.;

/// Only the parts of a font that are used take up memory.
fn fonts() -> &'static [FontRef<'static>] {
    static FONTS: OnceLock<Vec<FontRef<'static>>> = OnceLock::new();
    FONTS.get_or_init(|| [("OneUISansKR-VF.ttf", 0), ("Roboto-Regular.ttf", 0), ("NotoSansCJK-Regular.ttc", 1)].into_iter().filter_map(|(name, index)| {
        let file = File::open(format!("/system/fonts/{name}")).ok()?;
        // SAFETY: the system partition cannot change while the phone runs.
        let data: &'static Mmap = Box::leak(Box::new(unsafe { Mmap::map(&file).ok()? }));
        let mut font = FontRef::try_from_slice_and_index(data, index).ok()?;
        font.set_variation(b"wght", 600.);
        Some(font)
    }).collect())
}

fn width(c: char) -> f32 { font(c).map_or(0., |f| f.as_scaled(SIZE).h_advance(f.glyph_id(c))) }
fn font(c: char) -> Option<&'static FontRef<'static>> { fonts().iter().find(|f| f.glyph_id(c).0 != 0).or(fonts().first()) }

/// Breaks at spaces where possible, and ends with dots when there is more than fits.
fn wrap(text: &str, room: f32, width: impl Fn(char) -> f32) -> Vec<String> {
    let (mut lines, mut line, mut used): (Vec<String>, String, f32) = (Vec::new(), String::new(), 0.);
    let mut chars = text.trim().chars().map(|c| if c.is_whitespace() { ' ' } else { c }).peekable();
    while let Some(c) = chars.next() {
        if used + width(c) > room {
            if lines.len() == 2 {
                while used + width('…') > room { used -= line.pop().map_or(room, &width) }
                line.push('…');
                break;
            }
            let rest = line.rfind(' ').filter(|i| *i > line.len() / 2).map(|i| { let rest = line[i + 1..].to_string(); line.truncate(i); rest }).unwrap_or_default();
            lines.push(std::mem::replace(&mut line, rest));
            used = line.chars().map(&width).sum();
            if c == ' ' && line.is_empty() { continue }
        }
        line.push(c);
        used += width(c);
    }
    lines.push(line);
    lines
}

/// RGBA with the colour multiplied by the opacity.
pub fn draw(text: &str, w: usize, h: usize, room: f32, look: crate::look::Look) -> Vec<u8> {
    let lines = wrap(text, room.min(w as f32) - 60., width);
    let wide = lines.iter().map(|l| l.chars().map(width).sum::<f32>()).fold(0., f32::max);
    let (bw, bh) = (wide + 52., LINE * lines.len() as f32 + 22.);
    let (left, top) = ((w as f32 - bw) / 2., h as f32 - bh - 2.);
    let (rgb, dark, strength) = (look.rgb(), look.dark_text(), look.opacity as f32 / 100.);
    let mut out = vec![0u8; w * h * 4];
    let radius = (bh / 2.).min(34.);
    for y in 0..h { for x in 0..w {
        let (dx, dy) = (((x as f32 + 0.5 - left - bw / 2.).abs() - bw / 2. + radius).max(0.), ((y as f32 + 0.5 - top - bh / 2.).abs() - bh / 2. + radius).max(0.));
        let inside = radius + 0.5 - (dx * dx + dy * dy).sqrt();
        // A thin light edge keeps it apart from dark screens.
        let (a, edge) = (inside.clamp(0., 1.), 1. - (inside - 2.).clamp(0., 1.));
        let a = a * strength;
        for i in 0..3 { out[(y * w + x) * 4 + i] = ((rgb[i] + (128. - rgb[i]) * edge * 0.6) * a) as u8 }
        out[(y * w + x) * 4 + 3] = (255. * a) as u8;
    } }
    // The less box there is, the more the letters need a shadow of their own.
    let shadow = if dark { 0. } else { (1.3 - strength).clamp(0., 1.) };
    for (reach, ink, alpha) in [(2i32, 0., shadow), (0, if dark { 0. } else { 255. }, 1.)] { if alpha > 0. { for (i, line) in lines.iter().enumerate() {
        let mut x = (w as f32 - line.chars().map(width).sum::<f32>()) / 2.;
        for c in line.chars() {
            let Some(font) = font(c) else { continue };
            let glyph = font.glyph_id(c).with_scale_and_position(PxScale::from(SIZE), point(x, top + 11. + LINE * (i as f32 + 0.78)));
            x += width(c);
            let Some(shape) = font.outline_glyph(glyph) else { continue };
            let at = shape.px_bounds().min;
            shape.draw(|u, v, a| {
                let (x, y, a) = (at.x as i32 + u as i32, at.y as i32 + v as i32, a.min(1.) * alpha);
                for (dx, dy) in (-reach..=reach).step_by(2).flat_map(|dx| (-reach..=reach).step_by(2).map(move |dy| (dx, dy))) {
                    let (x, y) = (x + dx, y + dy);
                    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 { continue }
                    for (i, p) in out[(y as usize * w + x as usize) * 4..][..4].iter_mut().enumerate() { *p = (*p as f32 + (if i == 3 { 255. } else { ink } - *p as f32) * a) as u8 }
                }
            });
        }
    } } }
    out
}

