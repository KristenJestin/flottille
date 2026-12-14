//! The pictures a message carries: how many, how big, and the scaling of those that are larger
//! than any provider looks at. The daemon and the window both read it, so there is one answer.

use std::io::Cursor;

use image::{
    AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader,
    codecs::{gif::GifDecoder, jpeg::JpegEncoder, webp::WebPDecoder},
    imageops,
};

/// Most pictures one message carries. The providers take far more per request (the Claude API
/// 100 or more, the OpenAI API 1500, OpenCode defers to its provider); 20 is also where the
/// Claude API starts to ask every picture to be at most `MAX_SIDE` px on its long side.
pub const MAX_IMAGES: usize = 20;
/// The biggest one picture is, in bytes, once stored.
pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
/// The longest side of a picture kept, in pixels: what the Claude API asks of every picture of a
/// request of more than 20, and what OpenCode's own normalisation uses.
pub const MAX_SIDE: u32 = 2000;

/// The picture, scaled down to `MAX_SIDE` px on its long side when it is larger, in the same
/// format (a PNG stays a PNG, a JPEG a JPEG), keeping its proportions. Left as it is when it is
/// small enough, when it is a GIF or a WebP (they may be animated, and the encoder for WebP only
/// writes lossless files, which would weigh more), and when it cannot be read: this is a favour
/// to the byte caps, never a check.
pub fn scaled_down(mime: &str, bytes: Vec<u8>) -> Vec<u8> {
    let Some(format) = scaled_format(mime) else {
        return bytes;
    };
    let reader = || ImageReader::with_format(Cursor::new(&bytes), format);
    // The header alone says the size: a picture that fits is never decoded.
    let Ok((width, height)) = reader().into_dimensions() else {
        return bytes;
    };
    if width.max(height) <= MAX_SIDE {
        return bytes;
    }
    let Ok(picture) = reader().decode() else {
        return bytes;
    };
    let small = picture.resize(MAX_SIDE, MAX_SIDE, imageops::FilterType::Lanczos3);
    match encode(&small, format) {
        Some(scaled) => scaled,
        None => bytes,
    }
}

/// The shortest long side `fit_under` goes down to.
pub const MIN_SIDE: u32 = 500;

/// A picture made to fit a byte cap.
#[derive(Debug)]
pub struct Fitted {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// It is the first frame of an animation.
    pub first_frame: bool,
}

/// The most pixels `fit_under` decodes (8000 x 8000), read from the header before a byte is
/// decoded: a small file can declare a picture of gigabytes, and scaling takes more memory still.
pub const MAX_DECODE_PIXELS: u64 = 64_000_000;
/// The longest side `fit_under` decodes, read from the header as the pixel count is: scaling
/// samples one axis first into a buffer of 16 bytes a pixel, so a picture of 64 million pixels on
/// one row asks a gigabyte a time. Every camera's picture fits, and with `MAX_DECODE_PIXELS` the
/// buffer stays near 256 MiB.
pub const MAX_DECODE_SIDE: u32 = 16384;
/// The most memory decoding a picture for `fit_under` may take, in bytes: `MAX_DECODE_PIXELS` at
/// four bytes each, with room.
const MAX_FIT_DECODE_BYTES: u64 = 320 * 1024 * 1024;

/// The picture made to weigh `cap` bytes at most, for one that is neither a message's nor stored
/// at its own size (a connection's result). It is scaled down to `MAX_SIDE` as `scaled_down` does;
/// still over the cap, its long side is halved down to `MIN_SIDE`, and a PNG that does not fit at
/// one size is tried as a JPEG (a PNG with transparency loses it) before the next, smaller one. A
/// GIF or a WebP that is scaled becomes a PNG or a JPEG too. An animation is made its first frame
/// whatever its size: the others are not checked, and what is not checked is not sent.
/// `Ok(None)` when nothing is to be done: a picture that already fits as it is, and one that fits
/// at no size (the caller leaves it out). `Err` says why the picture is not to be sent at all: its
/// header cannot be read, it declares more than `MAX_DECODE_PIXELS` or a side over
/// `MAX_DECODE_SIDE`, or it cannot be decoded (cut short, damaged).
pub fn fit_under(mime: &str, bytes: &[u8], cap: usize) -> Result<Option<Fitted>, String> {
    let format = format_of(mime).ok_or("its header cannot be read")?;
    let reader = || ImageReader::with_format(Cursor::new(bytes), format);
    let (width, height) = reader()
        .into_dimensions()
        .map_err(|_| "its header cannot be read")?;
    if width.max(height) > MAX_DECODE_SIDE {
        return Err(format!("over {MAX_DECODE_SIDE} px on a side"));
    }
    if u64::from(width) * u64::from(height) > MAX_DECODE_PIXELS {
        return Err(format!("over {} megapixels", MAX_DECODE_PIXELS / 1_000_000));
    }
    let long = width.max(height);
    // A lossy WebP cut short is decoded without a word: the length it declares says it.
    if format == ImageFormat::WebP && !whole_webp(bytes) {
        return Err("it cannot be decoded".to_owned());
    }
    // Decoded even when it fits: a picture cut short or damaged is refused by the provider.
    let mut limited = reader();
    limited.limits(fit_limits());
    let picture = limited.decode().map_err(|_| "it cannot be decoded")?;
    let first_frame = is_animation(format, bytes);
    if !first_frame && long <= MAX_SIDE && bytes.len() <= cap {
        return Ok(None);
    }
    let mut side = long.min(MAX_SIDE);
    loop {
        let resized;
        let shown = if long > side {
            resized = picture.resize(side, side, imageops::FilterType::Lanczos3);
            &resized
        } else {
            &picture
        };
        let formats: &[ImageFormat] = match format {
            ImageFormat::Jpeg => &[ImageFormat::Jpeg],
            _ => &[ImageFormat::Png, ImageFormat::Jpeg],
        };
        for &candidate in formats {
            let Some(encoded) = encode(shown, candidate) else {
                continue;
            };
            if encoded.len() <= cap {
                return Ok(Some(Fitted {
                    mime: if candidate == ImageFormat::Png {
                        "image/png"
                    } else {
                        "image/jpeg"
                    },
                    bytes: encoded,
                    width: shown.width(),
                    height: shown.height(),
                    first_frame,
                }));
            }
        }
        if side <= MIN_SIDE {
            return Ok(None);
        }
        side = (side / 2).max(MIN_SIDE);
    }
}

fn fit_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_FIT_DECODE_BYTES);
    limits
}

/// Whether a GIF or a WebP holds more than one picture. A second frame that cannot be read still
/// makes a GIF an animation.
fn is_animation(format: ImageFormat, bytes: &[u8]) -> bool {
    match format {
        ImageFormat::Gif => GifDecoder::new(Cursor::new(bytes)).is_ok_and(|mut decoder| {
            decoder.set_limits(fit_limits()).is_ok() && decoder.into_frames().nth(1).is_some()
        }),
        ImageFormat::WebP => {
            WebPDecoder::new(Cursor::new(bytes)).is_ok_and(|decoder| decoder.has_animation())
        }
        _ => false,
    }
}

/// Whether a WebP holds all the bytes its header declares.
fn whole_webp(bytes: &[u8]) -> bool {
    bytes
        .get(4..8)
        .and_then(|size| size.try_into().ok())
        .is_some_and(|size| u32::from_le_bytes(size) as usize <= bytes.len() - 8)
}

/// Whether `scaled_down` would decode and resize this picture. Only its header is read, so the
/// answer is cheap: a caller that must not wait for the scaling asks first.
pub fn needs_scaling(mime: &str, bytes: &[u8]) -> bool {
    let Some(format) = scaled_format(mime) else {
        return false;
    };
    ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .is_ok_and(|(width, height)| width.max(height) > MAX_SIDE)
}

/// The size in pixels a picture (png, jpeg, gif or webp) declares, read from its header alone:
/// what the window needs to fit it large without decoding it.
pub fn dimensions(mime: &str, bytes: &[u8]) -> Option<(u32, u32)> {
    ImageReader::with_format(Cursor::new(bytes), format_of(mime)?)
        .into_dimensions()
        .ok()
}

/// Why a picture is not made a thumbnail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Its type is none a thumbnail is made of, or its bytes do not begin as that type.
    NotAPicture,
    /// It declares more pixels than a thumbnail is worth the memory of: said by its header,
    /// before anything is decoded.
    TooLarge,
    /// Its header or its data cannot be read.
    Unreadable,
}

/// The most memory decoding a picture for a thumbnail may take, in bytes.
const MAX_DECODE_BYTES: u64 = 64 * 1024 * 1024;

/// The thumbnail of a picture (png, jpeg, gif or webp), as PNG bytes of exactly `fit` (width,
/// height), its middle kept. The size it declares is read first, from its header alone, and a
/// picture over `MAX_SIDE` on a side is refused before a byte is decoded (a small file can
/// declare a picture of gigabytes); what is decoded is limited in memory too, and is the first
/// frame of a GIF, never the thousands it may hold.
pub fn thumbnail(mime: &str, bytes: &[u8], fit: (u32, u32)) -> Result<Vec<u8>, Refused> {
    let picture = decoded(mime, bytes)?;
    let small = picture.resize_to_fill(fit.0, fit.1, imageops::FilterType::Triangle);
    let mut out = Cursor::new(Vec::new());
    small
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|_| Refused::Unreadable)?;
    Ok(out.into_inner())
}

/// A picture (png, jpeg, gif or webp) as PNG bytes of its own size, decoded as [`thumbnail`]
/// decodes it: refused over `MAX_SIDE` on a side before a byte is decoded, and the first frame of
/// an animation. A picture written in a message is drawn from it.
pub fn still(mime: &str, bytes: &[u8]) -> Result<Vec<u8>, Refused> {
    let picture = decoded(mime, bytes)?;
    let mut out = Cursor::new(Vec::new());
    picture
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|_| Refused::Unreadable)?;
    Ok(out.into_inner())
}

/// The picture decoded, within the bounds of [`thumbnail`].
fn decoded(mime: &str, bytes: &[u8]) -> Result<DynamicImage, Refused> {
    let format = format_of(mime).ok_or(Refused::NotAPicture)?;
    if !is_picture(mime, bytes) {
        return Err(Refused::NotAPicture);
    }
    let reader = || ImageReader::with_format(Cursor::new(bytes), format);
    let (width, height) = reader()
        .into_dimensions()
        .map_err(|_| Refused::Unreadable)?;
    if width.max(height) > MAX_SIDE {
        return Err(Refused::TooLarge);
    }
    let mut reader = reader();
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    reader.decode().map_err(|_| Refused::Unreadable)
}

/// Whether the picture `bytes` (any type the `image` crate reads) is of one colour, each channel
/// within a few steps of its first pixel's: a page not painted yet. One that does not decode is
/// none.
pub fn one_colour(bytes: &[u8]) -> bool {
    let Ok(picture) = image::load_from_memory(bytes) else {
        return false;
    };
    let picture = picture.to_rgb8();
    let Some(first) = picture.pixels().next().copied() else {
        return false;
    };
    picture
        .pixels()
        .all(|pixel| pixel.0.iter().zip(first.0).all(|(a, b)| a.abs_diff(b) <= 4))
}

/// A picture (png or jpeg) made a small JPEG `width` pixels wide at most, never enlarged, its
/// proportions kept, and its size: a browser's picture in the window (#1691). Its size is read
/// from its header first, and what is decoded is bounded as `fit_under` bounds it; `None` for
/// what is no such picture or is too large to decode.
pub fn small_jpeg(bytes: &[u8], width: u32, quality: u8) -> Option<(Vec<u8>, (u32, u32))> {
    let format = match () {
        _ if is_picture("image/png", bytes) => ImageFormat::Png,
        _ if is_picture("image/jpeg", bytes) => ImageFormat::Jpeg,
        _ => return None,
    };
    let reader = || ImageReader::with_format(Cursor::new(bytes), format);
    let (wide, high) = reader().into_dimensions().ok()?;
    if wide.max(high) > MAX_DECODE_SIDE || u64::from(wide) * u64::from(high) > MAX_DECODE_PIXELS {
        return None;
    }
    let mut reader = reader();
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_FIT_DECODE_BYTES);
    reader.limits(limits);
    let picture = reader.decode().ok()?;
    let picture = match picture.width() > width {
        true => picture.resize(width, u32::MAX, imageops::FilterType::Triangle),
        false => picture,
    };
    let rgb = picture.to_rgb8();
    let size = (rgb.width(), rgb.height());
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(rgb)
        .write_with_encoder(JpegEncoder::new_with_quality(&mut out, quality))
        .ok()?;
    Some((out.into_inner(), size))
}

/// Whether these bytes begin as a picture of that type (png, jpeg, gif or webp): the signature
/// alone, since a file is named by an extension its writer chose.
pub fn is_picture(mime: &str, bytes: &[u8]) -> bool {
    match mime {
        "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => bytes.starts_with(&[0xFF, 0xD8, 0xFF]),
        "image/gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
        "image/webp" => bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        _ => false,
    }
}

fn format_of(mime: &str) -> Option<ImageFormat> {
    match mime {
        "image/png" => Some(ImageFormat::Png),
        "image/jpeg" => Some(ImageFormat::Jpeg),
        "image/gif" => Some(ImageFormat::Gif),
        "image/webp" => Some(ImageFormat::WebP),
        _ => None,
    }
}

fn scaled_format(mime: &str) -> Option<ImageFormat> {
    match mime {
        "image/png" => Some(ImageFormat::Png),
        "image/jpeg" => Some(ImageFormat::Jpeg),
        _ => None,
    }
}

fn encode(picture: &DynamicImage, format: ImageFormat) -> Option<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    match format {
        ImageFormat::Jpeg => DynamicImage::ImageRgb8(picture.to_rgb8())
            .write_with_encoder(JpegEncoder::new_with_quality(&mut out, 90))
            .ok()?,
        _ => picture.write_to(&mut out, format).ok()?,
    }
    Some(out.into_inner())
}

/// The text that stands for a picture where it was put in a message, and where the agent finds
/// it: `[Image 1: photo.png]`, numbered from 1 in the message's order. Its name never holds a
/// `]` nor a line break, so that the marker reads back whole.
pub fn marker(number: usize, name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| if c == ']' || c.is_control() { ' ' } else { c })
        .collect();
    format!("[Image {number}: {}]", name.trim())
}

/// A marker found in a text by [`markers`]: where it is, its number and its picture's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    pub range: std::ops::Range<usize>,
    pub number: usize,
    pub name: String,
}

/// The markers of `text` ([`marker`]), in their order.
pub fn markers(text: &str) -> Vec<Marker> {
    const OPEN: &str = "[Image ";
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find(OPEN).map(|at| from + at) {
        from = at + OPEN.len();
        let rest = &text[from..];
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let Some(after) = rest[digits..].strip_prefix(": ") else {
            continue;
        };
        let Some(close) = after
            .find([']', '\n'])
            .filter(|&close| after[close..].starts_with(']'))
        else {
            continue;
        };
        let Ok(number) = rest[..digits].parse() else {
            continue;
        };
        let end = from + digits + 2 + close + 1;
        found.push(Marker {
            range: at..end,
            number,
            name: after[..close].to_owned(),
        });
        from = end;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_reads_back_where_it_was_put() {
        let text = format!(
            "see {} and {}, [Image x: no]",
            marker(1, "a.png"),
            marker(2, "b]c\nd.png")
        );
        let found = markers(&text);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!((found[0].number, found[0].name.as_str()), (1, "a.png"));
        assert_eq!(&text[found[0].range.clone()], "[Image 1: a.png]");
        assert_eq!((found[1].number, found[1].name.as_str()), (2, "b c d.png"));
    }

    fn picture(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        let rgb = DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8])
        }));
        rgb.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    #[test]
    fn a_picture_is_told_by_its_signature() {
        let png = picture(4, 4, ImageFormat::Png);
        let jpeg = picture(4, 4, ImageFormat::Jpeg);
        assert!(is_picture("image/png", &png));
        assert!(is_picture("image/jpeg", &jpeg));
        assert!(is_picture("image/gif", b"GIF89a\x01\x00"));
        assert!(is_picture("image/webp", b"RIFF\x00\x00\x00\x00WEBPVP8 "));
        assert!(!is_picture("image/png", &jpeg));
        assert!(!is_picture("image/png", b"<p>not a picture</p>"));
        assert!(!is_picture("image/svg+xml", b"<svg/>"));
    }

    /// A PNG of `width` by `height` that is only its header and a stub of data: the data a decoder would need is not
    /// there, so a refusal that comes from anything but the header would be another error.
    fn png_declaring(width: u32, height: u32) -> Vec<u8> {
        let chunk = |kind: &[u8; 4], data: &[u8]| {
            let mut out = (data.len() as u32).to_be_bytes().to_vec();
            let mut body = kind.to_vec();
            body.extend_from_slice(data);
            let mut crc = 0xFFFF_FFFFu32;
            for byte in &body {
                crc ^= u32::from(*byte);
                for _ in 0..8 {
                    crc = if crc & 1 == 1 {
                        (crc >> 1) ^ 0xEDB8_8320
                    } else {
                        crc >> 1
                    };
                }
            }
            out.extend_from_slice(&body);
            out.extend_from_slice(&(!crc).to_be_bytes());
            out
        };
        let mut header = width.to_be_bytes().to_vec();
        header.extend_from_slice(&height.to_be_bytes());
        header.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend(chunk(b"IHDR", &header));
        png.extend(chunk(b"IDAT", &[0]));
        png.extend(chunk(b"IEND", &[]));
        png
    }

    #[test]
    fn a_small_file_declaring_a_huge_picture_is_refused_before_any_decoding() {
        // 11000 x 11000 pixels is 484 MB decoded; the bytes are a header and nothing else, so
        // a decoder would fail on its data: only the header's size can refuse it as too large.
        assert_eq!(
            thumbnail("image/png", &png_declaring(11_000, 11_000), (128, 88)),
            Err(Refused::TooLarge)
        );
        assert_eq!(
            thumbnail("image/png", &png_declaring(1, MAX_SIDE + 1), (128, 88)),
            Err(Refused::TooLarge)
        );
        // At the limit, it is the data that is missing.
        assert_eq!(
            thumbnail("image/png", &png_declaring(MAX_SIDE, MAX_SIDE), (128, 88)),
            Err(Refused::Unreadable)
        );
    }

    #[test]
    fn a_thumbnail_is_the_size_asked_and_a_gif_gives_its_first_frame() {
        let png = thumbnail("image/png", &picture(300, 100, ImageFormat::Png), (128, 88)).unwrap();
        assert_eq!(size_of(&png).0, 128);
        let mut gif = Cursor::new(Vec::new());
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut gif);
            for shade in [10u8, 200] {
                let frame = image::Frame::new(image::RgbaImage::from_pixel(
                    40,
                    30,
                    image::Rgba([shade, 0, 0, 255]),
                ));
                encoder.encode_frame(frame).unwrap();
            }
        }
        let first = thumbnail("image/gif", &gif.into_inner(), (16, 12)).unwrap();
        let decoded = image::load_from_memory(&first).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (16, 12));
        assert!(
            decoded.get_pixel(8, 6)[0] < 100,
            "the first frame, not the last"
        );
    }

    #[test]
    fn a_still_is_the_picture_at_its_own_size_and_the_first_frame_of_a_gif() {
        let png = still("image/jpeg", &picture(300, 100, ImageFormat::Jpeg)).unwrap();
        assert_eq!(size_of(&png), (300, 100, Some(ImageFormat::Png)));
        let first = still("image/gif", &animated_gif(40, 30)).unwrap();
        let decoded = image::load_from_memory(&first).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (40, 30));
        assert!(
            decoded.get_pixel(20, 15)[0] < 100,
            "the first frame, not the last"
        );
        assert_eq!(
            still("image/png", &png_declaring(MAX_SIDE + 1, 1)),
            Err(Refused::TooLarge)
        );
    }

    #[test]
    fn what_is_no_picture_is_refused() {
        assert_eq!(
            thumbnail("image/png", b"<p>text</p>", (8, 8)),
            Err(Refused::NotAPicture)
        );
        assert_eq!(
            thumbnail("image/svg+xml", b"<svg/>", (8, 8)),
            Err(Refused::NotAPicture)
        );
    }

    fn size_of(bytes: &[u8]) -> (u32, u32, Option<ImageFormat>) {
        let reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .unwrap();
        let format = reader.format();
        let (w, h) = reader.into_dimensions().unwrap();
        (w, h, format)
    }

    #[test]
    fn a_big_png_is_scaled_to_its_long_side_and_stays_a_png() {
        let scaled = scaled_down("image/png", picture(3000, 1500, ImageFormat::Png));
        assert_eq!(size_of(&scaled), (2000, 1000, Some(ImageFormat::Png)));
    }

    #[test]
    fn a_tall_jpeg_is_scaled_and_stays_a_jpeg() {
        let scaled = scaled_down("image/jpeg", picture(1000, 4000, ImageFormat::Jpeg));
        assert_eq!(size_of(&scaled), (500, 2000, Some(ImageFormat::Jpeg)));
    }

    #[test]
    fn a_picture_that_fits_is_left_byte_for_byte() {
        let png = picture(2000, 1200, ImageFormat::Png);
        assert_eq!(scaled_down("image/png", png.clone()), png);
    }

    #[test]
    fn only_a_picture_that_is_scaled_is_said_to_need_it() {
        assert!(needs_scaling(
            "image/png",
            &picture(3000, 1500, ImageFormat::Png)
        ));
        assert!(!needs_scaling(
            "image/png",
            &picture(2000, 1200, ImageFormat::Png)
        ));
        assert!(!needs_scaling("image/gif", b"GIF89a"));
        assert!(!needs_scaling("image/png", b"not a picture"));
    }

    #[test]
    fn what_is_not_a_picture_or_not_scaled_is_left_as_it_is() {
        let junk = b"\x89PNG\r\n\x1a\nnot a real picture".to_vec();
        assert_eq!(scaled_down("image/png", junk.clone()), junk);
        assert_eq!(scaled_down("image/gif", junk.clone()), junk);
    }

    /// A picture of a gradient and some noise: heavy as a PNG, much lighter as a JPEG.
    fn noisy(width: u32, height: u32) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |x, y| {
            let noise = ((x * 7919 + y * 104_729) % 13) as u8;
            image::Rgb([
                ((x / 4) as u8).wrapping_add(noise),
                ((y / 4) as u8).wrapping_add(noise),
                ((x + y) / 8) as u8,
            ])
        }))
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
        out.into_inner()
    }

    #[test]
    fn a_picture_that_fits_is_left_to_the_caller() {
        let png = picture(300, 200, ImageFormat::Png);
        assert!(fit_under("image/png", &png, png.len()).unwrap().is_none());
        for (mime, format) in [
            ("image/gif", ImageFormat::Gif),
            ("image/webp", ImageFormat::WebP),
        ] {
            let still = picture(30, 20, format);
            assert!(fit_under(mime, &still, still.len()).unwrap().is_none());
        }
    }

    #[test]
    fn a_picture_that_cannot_be_read_is_not_to_be_sent() {
        assert!(fit_under("image/png", b"junk", 1).is_err());
        assert!(fit_under("image/gif", b"GIF89a", 1).is_err());
        let png = picture(300, 200, ImageFormat::Png);
        assert!(fit_under("image/png", &png[..png.len() / 2], png.len()).is_err());
    }

    #[test]
    fn a_picture_declaring_more_than_it_may_is_not_decoded() {
        // Whatever refuses them, the header or the pixel count, no byte of data is decoded (there
        // is none to decode).
        for (width, height) in [(1 << 28, 1), (9000, 8000), (8000, 8001)] {
            let declared = png_declaring(width, height);
            assert!(
                fit_under("image/png", &declared, 1 << 20).is_err(),
                "{width}x{height}"
            );
        }
    }

    #[test]
    fn a_picture_with_a_side_too_long_is_not_decoded() {
        // Within the pixel bound, yet scaling one row of 64 million pixels asks gigabytes of
        // buffer: each side is bounded too, and the line says which bound.
        for (width, height) in [(64_000_000, 1), (1, 64_000_000), (16_385, 1)] {
            let declared = png_declaring(width, height);
            let error = fit_under("image/png", &declared, 1 << 20).unwrap_err();
            assert!(error.contains("px on a side"), "{width}x{height}: {error}");
        }
    }

    /// A GIF of two frames of `width` by `height`, a dark red one then a light one.
    fn animated_gif(width: u32, height: u32) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut out);
            for red in [10u8, 200] {
                let frame =
                    image::RgbaImage::from_pixel(width, height, image::Rgba([red, 0, 0, 255]));
                encoder.encode_frame(image::Frame::new(frame)).unwrap();
            }
        }
        out.into_inner()
    }

    /// The same as a WebP, assembled from the lossless frames the encoder writes: it writes no
    /// animation.
    fn animated_webp(width: u32, height: u32) -> Vec<u8> {
        let chunk = |kind: &[u8; 4], body: &[u8]| {
            let mut out = kind.to_vec();
            out.extend((body.len() as u32).to_le_bytes());
            out.extend(body);
            out.resize(out.len() + body.len() % 2, 0);
            out
        };
        let three = |value: u32| value.to_le_bytes()[..3].to_vec();
        let canvas = [three(width - 1), three(height - 1)].concat();
        let mut body = b"WEBP".to_vec();
        // The flag of an animation.
        body.extend(chunk(b"VP8X", &[vec![2, 0, 0, 0], canvas.clone()].concat()));
        body.extend(chunk(b"ANIM", &[0; 6]));
        for red in [10u8, 200] {
            let mut still = Cursor::new(Vec::new());
            DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
                width,
                height,
                image::Rgb([red, 0, 0]),
            ))
            .write_to(&mut still, ImageFormat::WebP)
            .unwrap();
            // Where, how large, how long, no flag; then the frame's own chunk.
            let mut frame = [vec![0; 6], canvas.clone(), three(100), vec![0]].concat();
            frame.extend(&still.into_inner()[12..]);
            body.extend(chunk(b"ANMF", &frame));
        }
        chunk(b"RIFF", &body)
    }

    fn red_at_the_middle(bytes: &[u8]) -> u8 {
        let shown = image::load_from_memory(bytes).unwrap().to_rgb8();
        shown.get_pixel(shown.width() / 2, shown.height() / 2)[0]
    }

    #[test]
    fn an_animation_is_made_its_first_frame_whatever_its_size() {
        for (mime, bytes) in [
            ("image/gif", animated_gif(40, 30)),
            ("image/webp", animated_webp(40, 30)),
        ] {
            let fitted = fit_under(mime, &bytes, 1 << 20).unwrap().unwrap();
            assert!(fitted.first_frame, "{mime}");
            assert_eq!(fitted.mime, "image/png", "{mime}");
            assert_eq!((fitted.width, fitted.height), (40, 30), "{mime}");
            assert!(red_at_the_middle(&fitted.bytes) < 100, "{mime}");
        }
    }

    #[test]
    fn an_animation_cut_after_its_first_frame_gives_only_that_frame() {
        let gif = animated_gif(40, 30);
        let fitted = fit_under("image/gif", &gif[..gif.len() - 5], 1 << 20)
            .unwrap()
            .unwrap();
        assert!(fitted.first_frame);
        assert!(red_at_the_middle(&fitted.bytes) < 100);
    }

    #[test]
    fn a_webp_shorter_than_it_declares_is_not_to_be_sent() {
        // A lossy WebP cut short is decoded without a word: its declared length is what says it.
        let mut webp = picture(30, 20, ImageFormat::WebP);
        let declared = webp.len() as u32 - 8 + 100;
        webp[4..8].copy_from_slice(&declared.to_le_bytes());
        assert!(fit_under("image/webp", &webp, 1 << 20).is_err());
        let animation = animated_webp(40, 30);
        assert!(fit_under("image/webp", &animation[..animation.len() - 5], 1 << 20).is_err());
    }

    #[test]
    fn a_large_gif_or_webp_is_scaled_down() {
        for (mime, format) in [
            ("image/gif", ImageFormat::Gif),
            ("image/webp", ImageFormat::WebP),
        ] {
            // Past what the providers read, too: it is scaled, not left out.
            for width in [3000, 8001] {
                let fitted = fit_under(mime, &picture(width, 40, format), 5 << 20)
                    .unwrap()
                    .unwrap();
                assert_eq!(fitted.width, MAX_SIDE, "{mime} {width}");
                assert!(!fitted.first_frame, "{mime} {width}");
            }
        }
    }

    #[test]
    fn a_picture_over_the_cap_is_halved_until_it_fits_or_reaches_the_least() {
        let png = noisy(1600, 800);
        // Over any size: nothing fits, down to the least side.
        assert!(fit_under("image/png", &png, 10).unwrap().is_none());
        let fitted = fit_under("image/png", &png, png.len() / 3)
            .unwrap()
            .unwrap();
        assert!(fitted.bytes.len() <= png.len() / 3);
        assert!(fitted.width.max(fitted.height) >= MIN_SIDE);
    }

    #[test]
    fn a_png_that_does_not_fit_is_tried_as_a_jpeg() {
        let png = noisy(1200, 600);
        let jpeg = encode(&image::load_from_memory(&png).unwrap(), ImageFormat::Jpeg).unwrap();
        assert!(jpeg.len() < png.len());
        let fitted = fit_under("image/png", &png, jpeg.len()).unwrap().unwrap();
        assert_eq!(fitted.mime, "image/jpeg");
        assert_eq!((fitted.width, fitted.height), (1200, 600));
    }
}
