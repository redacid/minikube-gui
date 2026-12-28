//! Pictures for the assistant: made small enough for every provider, and without what a camera writes into them.
use anyhow::{Context, Result, ensure};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbaImage};
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

/// Files the window offers to choose from.
pub const TYPES: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];
/// Models see no more than this many pixels in the longer side.
const SIDE: u32 = 2576;
/// Bytes of a file to read, and pixels to unpack, so that a wrong file cannot use up the memory.
const MAX_FILE: u64 = 50 << 20;
const MAX_PIXELS: u64 = 100_000_000;
/// Bytes to send. Base64 makes a third more of them, and some providers take 5 MB of that.
const MAX_SENT: usize = 3_500_000;

/// PNG or JPEG, ready to be sent. Cheap to clone.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub name: String,
    /// Empty if the file of an old conversation is gone.
    pub data: Arc<Vec<u8>>,
}

impl Picture {
    pub fn load(path: &Path) -> Result<Self> {
        let shown = crate::tools::short(path);
        let read = || -> Result<Vec<u8>> {
            let about = std::fs::metadata(path)?;
            ensure!(about.is_file(), "it is not a file");
            ensure!(about.len() <= MAX_FILE, "it is larger than {} MB", MAX_FILE >> 20);
            Ok(std::fs::read(path)?)
        };
        let bytes = read().with_context(|| format!("cannot read {shown}"))?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        Self::from_bytes(&name, &bytes).with_context(|| format!("{shown} is not a picture that can be sent: use PNG, JPEG, WebP or GIF"))
    }

    fn from_bytes(name: &str, bytes: &[u8]) -> Result<Self> {
        let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
        let exact = reader.format() != Some(ImageFormat::Jpeg);
        let mut decoder = reader.into_decoder()?;
        let (width, height) = decoder.dimensions();
        ensure!(u64::from(width) * u64::from(height) <= MAX_PIXELS, "it has too many pixels");
        // A new file has no field that says how the camera was held.
        let turned = decoder.orientation()?;
        let mut image = DynamicImage::from_decoder(decoder)?;
        image.apply_orientation(turned);
        Self::pack(name, image, exact)
    }

    /// From the clipboard.
    pub fn from_pixels(name: &str, width: u32, height: u32, rgba: Vec<u8>) -> Result<Self> {
        let image = RgbaImage::from_raw(width, height, rgba).context("the clipboard holds a broken picture")?;
        Self::pack(name, image.into(), true)
    }

    /// `exact` keeps every pixel of a screenshot, if that does not get too large.
    fn pack(name: &str, mut image: DynamicImage, exact: bool) -> Result<Self> {
        ensure!(image.width() > 0 && image.height() > 0, "it is empty");
        if image.width().max(image.height()) > SIDE {
            image = image.resize(SIDE, SIDE, FilterType::Triangle);
        }
        let mut data = vec![];
        if exact {
            image.write_to(&mut Cursor::new(&mut data), ImageFormat::Png)?;
        }
        if !exact || data.len() > MAX_SENT {
            data.clear();
            image.to_rgb8().write_with_encoder(JpegEncoder::new_with_quality(&mut data, 85))?;
        }
        let name: String = name.chars().filter(|c| !crate::assistant::is_hidden(*c) && !"[]".contains(*c)).take(80).collect();
        Ok(Self { name, data: data.into() })
    }

    fn is_png(&self) -> bool {
        self.data.starts_with(b"\x89PNG")
    }

    pub fn extension(&self) -> &'static str {
        if self.is_png() { "png" } else { "jpg" }
    }

    pub fn mime(&self) -> &'static str {
        if self.is_png() { "image/png" } else { "image/jpeg" }
    }

    /// Size and pixels of a copy that fits into a square of `side`.
    pub fn small(&self, side: u32) -> Option<([usize; 2], Vec<u8>)> {
        let image = image::load_from_memory(&self.data).ok()?.thumbnail(side, side).to_rgba8();
        Some(([image.width() as usize, image.height() as usize], image.into_raw()))
    }

    pub fn base64(&self) -> String {
        const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut text = String::with_capacity(self.data.len().div_ceil(3) * 4);
        for part in self.data.chunks(3) {
            let bits = part.iter().fold(0, |bits, b| bits << 8 | usize::from(*b)) << (8 * (3 - part.len()));
            for i in 0..4 {
                text.push(if i <= part.len() { char::from(DIGITS[bits >> (18 - 6 * i) & 63]) } else { '=' });
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_photo_is_made_smaller() {
        let mut photo = vec![];
        let image = DynamicImage::new_rgb8(4000, 1000);
        image.to_rgb8().write_with_encoder(JpegEncoder::new(&mut photo)).unwrap();
        let sent = Picture::from_bytes("a\u{1b}[b].jpg", &photo).unwrap();
        assert_eq!((sent.name.as_str(), sent.extension(), sent.mime()), ("ab.jpg", "jpg", "image/jpeg"));
        assert_eq!(image::load_from_memory(&sent.data).unwrap().width(), SIDE);
        assert_eq!(sent.small(100).unwrap().0, [100, 25]);
        let shot = Picture::from_pixels("shot", 2, 1, vec![255; 8]).unwrap();
        assert_eq!((shot.extension(), image::load_from_memory(&shot.data).unwrap().width()), ("png", 2));
        assert!(Picture::from_pixels("x", 2, 2, vec![0; 3]).is_err() && Picture::from_bytes("x", b"text").is_err());
        assert!(Picture::load(Path::new("/dev/null")).is_err() && Picture::load(Path::new("/nonexistent")).is_err());
    }

    #[test]
    fn base64_is_padded() {
        let text = |data: &str| Picture { name: String::new(), data: data.as_bytes().to_vec().into() }.base64();
        assert_eq!([text(""), text("f"), text("fo"), text("foo"), text("foob~\u{7f}")], ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYn5/"]);
    }
}
