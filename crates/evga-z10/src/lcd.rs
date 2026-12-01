//! The display (report 10, 88 bytes), decoded from AIDA64:
//! `0a ea 02 01 00 00 00 <checksum>` and then 80 characters, four rows of
//! twenty, in Windows-1252. The checksum makes the characters sum to zero.
//!
//! The keyboard draws only some of those codes as characters. From its own
//! screen: printable ASCII draws as text, 0xB0 is a real degree sign, 0xDB
//! lights the whole cell, codes under 0x20 draw nothing, 0x80 to 0x9F draw
//! noise from memory, and most of 0xA0 to 0xDF light the whole cell. So only
//! the codes whose look is known are ever sent: every other character is
//! first spelled in them (see [lcd_text]), and the preview in the app runs
//! the same table (data/lcdfold.json), so it shows what the keyboard shows.

use std::sync::OnceLock;

use crate::protocol::{RID_LCD, csum, size};

pub const LCD_COLS: usize = 20;
pub const LCD_ROWS: usize = 4;

/// Windows-1252 for one character, or `?` where it has none (the full block, which the
/// keyboard draws for 0xDB, is 0xDB).
pub fn cp1252(c: char) -> u8 {
    const HIGH: [(char, u8); 27] = [
        ('€', 0x80),
        ('‚', 0x82),
        ('ƒ', 0x83),
        ('„', 0x84),
        ('…', 0x85),
        ('†', 0x86),
        ('‡', 0x87),
        ('ˆ', 0x88),
        ('‰', 0x89),
        ('Š', 0x8A),
        ('‹', 0x8B),
        ('Œ', 0x8C),
        ('Ž', 0x8E),
        ('‘', 0x91),
        ('’', 0x92),
        ('“', 0x93),
        ('”', 0x94),
        ('•', 0x95),
        ('–', 0x96),
        ('—', 0x97),
        ('˜', 0x98),
        ('™', 0x99),
        ('š', 0x9A),
        ('›', 0x9B),
        ('œ', 0x9C),
        ('ž', 0x9E),
        ('Ÿ', 0x9F),
    ];
    if c == '█' {
        return 0xDB; // the keyboard lights the whole cell for this code
    }
    let u = c as u32;
    if u < 0x80 || (0xA0..=0xFF).contains(&u) {
        return u as u8;
    }
    HIGH.iter().find(|(h, _)| *h == c).map_or(b'?', |(_, b)| *b)
}

/// The characters the keyboard's screen draws, as its description lists
/// them (`displays`, `draws`): the printable ASCII characters, the degree
/// sign, and the full block.
pub const DRAWS: [&str; 3] = [" ~", "°", "█"];

fn draws() -> &'static ectomatter_protocol::text::Draws {
    static D: OnceLock<ectomatter_protocol::text::Draws> = OnceLock::new();
    D.get_or_init(|| ectomatter_protocol::text::Draws::of(&serde_json::json!(DRAWS)))
}

/// Whether the keyboard draws a character as itself.
pub fn lcd_draws(c: char) -> bool {
    draws().draws(c)
}

/// Text in only the characters the keyboard draws (ectomatter_protocol::text).
pub fn lcd_text(s: &str) -> String {
    draws().spell(s)
}

/// The rows as the keyboard will show them: in the characters it draws (see
/// [lcd_text]), padded or cut to twenty, four of them.
pub fn lcd_rows(rows: &[&str]) -> Vec<String> {
    (0..LCD_ROWS)
        .map(|i| {
            let r: String = rows
                .get(i)
                .copied()
                .map(lcd_text)
                .unwrap_or_default()
                .chars()
                .take(LCD_COLS)
                .collect();
            format!("{r:<LCD_COLS$}")
        })
        .collect()
}

pub fn lcd_frame(rows: &[&str]) -> Vec<u8> {
    lcd_frame_cmd(rows, 0x01)
}

/// The display's report with `cmd` in its fourth byte: 1 draws the rows; 0,
/// with the rows blank, hands the screen back to the keyboard's own screens,
/// as EVGA's software does on closing.
pub fn lcd_frame_cmd(rows: &[&str], cmd: u8) -> Vec<u8> {
    let text: Vec<u8> = lcd_rows(rows).concat().chars().map(cp1252).collect();
    let mut buf = vec![0u8; size(RID_LCD)];
    buf[0..4].copy_from_slice(&[RID_LCD, 0xEA, 0x02, cmd]);
    buf[7] = csum(&text);
    buf[8..8 + text.len()].copy_from_slice(&text);
    buf
}

/// The screen's size in dots, across and down: twenty by four cells of eight by eight.
pub const LCD_DOTS: (usize, usize) = (LCD_COLS * 8, LCD_ROWS * 8);

/// A picture's bytes: its dots row by row from the top, each row's from the
/// left, eight to a byte with the first in the highest bit (as a PBM file
/// packs them), each row whole bytes.
pub const LCD_PICTURE_BYTES: usize = LCD_DOTS.0.div_ceil(8) * LCD_DOTS.1;

/// A picture as the keyboard's firmware takes it (custom build 5 on, report 10
/// command 2; firmware/FINDINGS.md in the keyboard editor's repository): eight
/// pieces, each 80 columns of one row of cells (piece `n` is row `n / 2` from
/// the top, its left half for an even `n`), a column a byte with its top dot in
/// bit 7. The firmware puts the picture on the screen as piece 7 comes.
pub fn lcd_pieces(picture: &[u8]) -> [[u8; 80]; 8] {
    let stride = LCD_DOTS.0.div_ceil(8);
    let lit = |x: usize, y: usize| picture.get(y * stride + x / 8).is_some_and(|b| b >> (7 - x % 8) & 1 == 1);
    let mut pieces = [[0u8; 80]; 8];
    for (n, piece) in pieces.iter_mut().enumerate() {
        let (row, half) = (n / 2, n % 2);
        for (i, col) in piece.iter_mut().enumerate() {
            let x = half * 80 + i;
            *col = (0..8).filter(|b| lit(x, row * 8 + b)).map(|b| 0x80u8 >> b).sum();
        }
    }
    pieces
}

/// The report that carries piece `n` of a picture.
pub fn lcd_piece_report(n: u8, cols: &[u8; 80]) -> Vec<u8> {
    let mut buf = vec![0u8; size(RID_LCD)];
    buf[0..5].copy_from_slice(&[RID_LCD, 0xEA, 0x02, 0x02, n]);
    buf[7] = csum(cols);
    buf[8..88].copy_from_slice(cols);
    buf
}

#[cfg(test)]
mod fold_tests {
    use super::*;

    #[test]
    fn a_picture_goes_in_eight_pieces_of_columns() {
        let mut pic = vec![0u8; LCD_PICTURE_BYTES];
        let mut light = |x: usize, y: usize| pic[y * 20 + x / 8] |= 0x80 >> (x % 8);
        light(0, 0); // the top left dot
        light(159, 31); // the bottom right one
        light(80, 9); // row 1 of cells, its right half's first column, one dot down
        let p = lcd_pieces(&pic);
        assert_eq!(p[0][0], 0x80);
        assert_eq!(p[7][79], 0x01);
        assert_eq!(p[3][0], 0x40);
        assert_eq!(p.iter().flatten().filter(|b| **b != 0).count(), 3);
        let r = lcd_piece_report(3, &p[3]);
        assert_eq!(&r[..8], &[10, 0xEA, 0x02, 2, 3, 0, 0, 0xC0]);
        assert_eq!(r.len(), 88);
    }

    #[test]
    fn sends_only_what_the_keyboard_draws() {
        assert_eq!(lcd_text("São Paulo 22°C"), "Sao Paulo 22°C");
        assert_eq!(lcd_text("Москва"), "Moskva");
        assert_eq!(lcd_text("Αθήνα"), "Athina");
        assert_eq!(lcd_text("Straße – “quoted”…"), "Strasse - \"quoted\"...");
        assert_eq!(lcd_text("東京"), "??");
        assert_eq!(lcd_rows(&["Zürich"])[0], "Zurich              ");
        let f = lcd_frame(&["█°A"]);
        assert_eq!(&f[8..11], &[0xDB, 0xB0, b'A']);
        assert!(f[8..88].iter().all(|&b| (0x20..=0x7E).contains(&b) || b == 0xB0 || b == 0xDB));
    }
}
