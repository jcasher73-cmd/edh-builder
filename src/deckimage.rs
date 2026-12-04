//! One picture of the whole deck, for posting in Discord: every card's image
//! in a grid, ten across, the commander first, then the deck panel's groups,
//! then one of each basic land type with a "×12" badge for how many.
//!
//! Each card is downloaded at Scryfall's "normal" size (488 x 680) and
//! halved, so a 100-card deck is a 2,500 x 3,500 JPEG of about 1.5 MB, under
//! Discord's upload limit. Downloads are spaced like every other request, so
//! a full deck takes 10-15 s.

use crate::deck::Deck;
use crate::scryfall::{self, Card};
use image::{imageops, ImageBuffer, Rgb, RgbImage};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const COLS: u32 = 10;
const CARD_W: u32 = 244;
const CARD_H: u32 = 340;
const GAP: u32 = 8;
const BACKGROUND: Rgb<u8> = Rgb([24, 24, 28]);

/// One card in the picture: its image, and a count badge for basics.
pub struct Tile {
    url: String,
    count: Option<u32>,
}

/// The cards to put in the picture, in order.
pub fn tiles(deck: &Deck, commander: &Card) -> Vec<Tile> {
    let mut out = vec![Tile { url: commander.image_url(), count: None }];
    out.extend(deck.partner.iter().map(|p| Tile { url: scryfall::image_url_for_id(&p.id), count: None }));
    for (_, cards) in deck.grouped() {
        out.extend(cards.iter().map(|c| Tile { url: scryfall::image_url_for_id(&c.id), count: None }));
    }
    out.extend(deck.basics.iter().map(|(b, n)| Tile { url: scryfall::image_url_for_name(b), count: Some(*n) }));
    out
}

/// A 5 x 7 pixel font: just what a count badge needs.
fn glyph(c: char) -> Option<[u8; 7]> {
    Some(match c {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        '×' => [0b00000, 0b00000, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001],
        _ => return None,
    })
}

const SCALE: u32 = 6; // each font pixel becomes 6 x 6
const PAD: u32 = 14;

/// Draws "×N" on a dark, mostly opaque badge in the middle of a card tile.
fn badge(tile: &mut RgbImage, n: u32) {
    let text = format!("×{n}");
    let glyphs: Vec<[u8; 7]> = text.chars().filter_map(glyph).collect();
    let (char_w, gap) = (5 * SCALE, SCALE);
    let text_w = glyphs.len() as u32 * (char_w + gap) - gap;
    let (w, h) = (text_w + 2 * PAD, 7 * SCALE + 2 * PAD);
    let (x0, y0) = ((tile.width().saturating_sub(w)) / 2, (tile.height().saturating_sub(h)) / 2);
    for y in y0..(y0 + h).min(tile.height()) {
        for x in x0..(x0 + w).min(tile.width()) {
            let p = tile.get_pixel_mut(x, y);
            // 80% black over the art.
            p.0 = p.0.map(|v| v / 5);
        }
    }
    for (i, rows) in glyphs.iter().enumerate() {
        let gx = x0 + PAD + i as u32 * (char_w + gap);
        for (r, bits) in rows.iter().enumerate() {
            for col in 0..5 {
                if bits & (1 << (4 - col)) == 0 {
                    continue;
                }
                for dy in 0..SCALE {
                    for dx in 0..SCALE {
                        let (x, y) = (gx + col * SCALE + dx, y0 + PAD + r as u32 * SCALE + dy);
                        if x < tile.width() && y < tile.height() {
                            tile.put_pixel(x, y, Rgb([255, 255, 255]));
                        }
                    }
                }
            }
        }
    }
}

/// Where a finished picture stands.
pub struct Made {
    pub jpeg: Vec<u8>,
    /// Cards whose image couldn't be fetched (left as blank tiles).
    pub missing: usize,
}

/// Downloads every image and lays them out. `done` counts images fetched,
/// for a progress line.
pub async fn make(tiles: Vec<Tile>, done: Arc<AtomicUsize>) -> Result<Made, String> {
    let rows = (tiles.len() as u32).div_ceil(COLS).max(1);
    let cols = COLS.min(tiles.len() as u32).max(1);
    let width = GAP + cols * (CARD_W + GAP);
    let height = GAP + rows * (CARD_H + GAP);
    let mut canvas: RgbImage = ImageBuffer::from_pixel(width, height, BACKGROUND);
    let mut missing = 0;
    for (i, t) in tiles.iter().enumerate() {
        let tile = match crate::net::get_bytes(&t.url).await {
            Ok(bytes) => image::load_from_memory(&bytes).ok(),
            Err(_) => None,
        };
        done.fetch_add(1, Ordering::Relaxed);
        let Some(img) = tile else {
            missing += 1;
            continue;
        };
        let mut small = imageops::resize(&img.to_rgb8(), CARD_W, CARD_H, imageops::FilterType::Triangle);
        if let Some(n) = t.count {
            badge(&mut small, n);
        }
        let (col, row) = (i as u32 % COLS, i as u32 / COLS);
        imageops::replace(&mut canvas, &small, i64::from(GAP + col * (CARD_W + GAP)), i64::from(GAP + row * (CARD_H + GAP)));
    }
    if missing == tiles.len() {
        return Err("couldn't download any card images".into());
    }
    let mut jpeg = Vec::new();
    image::DynamicImage::ImageRgb8(canvas)
        .write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85))
        .map_err(|e| e.to_string())?;
    Ok(Made { jpeg, missing })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_draws_white_text_on_dark() {
        let mut tile: RgbImage = ImageBuffer::from_pixel(CARD_W, CARD_H, Rgb([200, 100, 50]));
        badge(&mut tile, 12);
        let white = tile.pixels().filter(|p| p.0 == [255, 255, 255]).count() as u32;
        // "×12": × has 9 lit pixels, 1 has 10, 2 has 14, each SCALE x SCALE.
        assert_eq!(white, (9 + 10 + 14) * SCALE * SCALE);
        // Darkened behind the text, untouched in the corners.
        assert_eq!(tile.get_pixel(CARD_W / 2 - 50, CARD_H / 2 - 25).0, [40, 20, 10]);
        assert_eq!(tile.get_pixel(0, 0).0, [200, 100, 50]);
        // Every count fits on the card.
        assert!(glyph('7').is_some());
        let mut wide: RgbImage = ImageBuffer::from_pixel(CARD_W, CARD_H, Rgb([0, 0, 0]));
        badge(&mut wide, 100);
    }

    /// Downloads 3 images: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_three_card_picture() {
        let tiles = vec![
            Tile { url: scryfall::image_url_for_name("Sol Ring"), count: None },
            Tile { url: scryfall::image_url_for_name("Forest"), count: Some(12) },
            Tile { url: "https://cards.scryfall.io/normal/front/0/0/not-a-card.jpg".into(), count: None },
        ];
        let done = Arc::new(AtomicUsize::new(0));
        let made = scryfall::block(make(tiles, done.clone())).unwrap();
        assert_eq!(done.load(Ordering::Relaxed), 3);
        assert_eq!(made.missing, 1);
        // To look at it: DECKIMAGE_OUT=some.jpg cargo test live_three -- --ignored
        if let Some(path) = std::env::var_os("DECKIMAGE_OUT") {
            std::fs::write(path, &made.jpeg).unwrap();
        }
        let img = image::load_from_memory(&made.jpeg).unwrap();
        assert_eq!((img.width(), img.height()), (GAP + 3 * (CARD_W + GAP), GAP + CARD_H + GAP));
    }
}
