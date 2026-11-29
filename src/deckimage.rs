//! One picture of the whole deck, for posting in Discord: every card's image
//! in a grid, ten across, the commander first, then the deck panel's groups,
//! then one of each basic land type.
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

/// The images to put in the picture, in order.
pub fn urls(deck: &Deck, commander: &Card) -> Vec<String> {
    let mut out = vec![commander.image_url()];
    for (_, cards) in deck.grouped() {
        out.extend(cards.iter().map(|c| scryfall::image_url_for_id(&c.id)));
    }
    out.extend(deck.basics.keys().map(|b| scryfall::image_url_for_name(b)));
    out
}

/// Where a finished picture stands.
pub struct Made {
    pub jpeg: Vec<u8>,
    /// Cards whose image couldn't be fetched (left as blank tiles).
    pub missing: usize,
}

/// Downloads every image and lays them out. `done` counts images fetched,
/// for a progress line.
pub async fn make(urls: Vec<String>, done: Arc<AtomicUsize>) -> Result<Made, String> {
    let rows = (urls.len() as u32).div_ceil(COLS).max(1);
    let cols = COLS.min(urls.len() as u32).max(1);
    let width = GAP + cols * (CARD_W + GAP);
    let height = GAP + rows * (CARD_H + GAP);
    let mut canvas: RgbImage = ImageBuffer::from_pixel(width, height, BACKGROUND);
    let mut missing = 0;
    for (i, url) in urls.iter().enumerate() {
        let tile = match crate::net::get_bytes(url).await {
            Ok(bytes) => image::load_from_memory(&bytes).ok(),
            Err(_) => None,
        };
        done.fetch_add(1, Ordering::Relaxed);
        let Some(img) = tile else {
            missing += 1;
            continue;
        };
        let small = imageops::resize(&img.to_rgb8(), CARD_W, CARD_H, imageops::FilterType::Triangle);
        let (col, row) = (i as u32 % COLS, i as u32 / COLS);
        imageops::replace(&mut canvas, &small, i64::from(GAP + col * (CARD_W + GAP)), i64::from(GAP + row * (CARD_H + GAP)));
    }
    if missing == urls.len() {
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

    /// Downloads 3 images: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_three_card_picture() {
        let urls = vec![
            scryfall::image_url_for_name("Sol Ring"),
            scryfall::image_url_for_name("Forest"),
            "https://cards.scryfall.io/normal/front/0/0/not-a-card.jpg".to_string(),
        ];
        let done = Arc::new(AtomicUsize::new(0));
        let made = scryfall::block(make(urls, done.clone())).unwrap();
        assert_eq!(done.load(Ordering::Relaxed), 3);
        assert_eq!(made.missing, 1);
        let img = image::load_from_memory(&made.jpeg).unwrap();
        assert_eq!((img.width(), img.height()), (GAP + 3 * (CARD_W + GAP), GAP + CARD_H + GAP));
    }
}
