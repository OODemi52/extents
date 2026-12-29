//! Read only a camera-supplied JPEG suitable for browsing. A missing,
//! undersized or malformed preview falls back to the normal RAW developer.
use super::EmbeddedPreviewPolicy;
use exif::{In, Reader, Tag};
use image::RgbaImage;
use rawler::formats::bmff::BoxHeader;
use std::io::Cursor;
use zune_jpeg::{
    zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
    JpegDecoder,
};

// Canon's CR3 camera preview UUID contains a PRVW box. The small THMB
// thumbnail may have letterboxing. Track zero is the full camera rendering.
const CANON_PREVIEW: [u8; 16] = [
    0xea, 0xf4, 0x2b, 0x5e, 0x1c, 0x98, 0x4b, 0x88, 0xb9, 0xfb, 0xb7, 0xdc, 0x40, 0x6e, 0x4d, 0x16,
];

pub(super) fn decode(bytes: &[u8], policy: EmbeddedPreviewPolicy) -> Option<RgbaImage> {
    let minimum = match policy {
        EmbeddedPreviewPolicy::None => return None,
        EmbeddedPreviewPolicy::Any => 0,
        EmbeddedPreviewPolicy::MinSize(size) => size,
    };
    if bytes.get(4..12) == Some(b"ftypcrx ") {
        let (jpeg, expected) = canon_preview(bytes)?;
        let image = decode_jpeg(jpeg, minimum, Some(expected))?;
        log::debug!("[preview] Canon PRVW {}x{}", image.width(), image.height());
        return Some(image);
    }

    let exif = Reader::new()
        .read_from_container(&mut Cursor::new(bytes))
        .ok()?;
    for directory in [In::PRIMARY, In::THUMBNAIL] {
        let field = |tag| {
            exif.get_field(tag, directory)?
                .value
                .get_uint(0)
                .map(|n| n as usize)
        };
        let (Some(offset), Some(length)) = (
            field(Tag::JPEGInterchangeFormat),
            field(Tag::JPEGInterchangeFormatLength),
        ) else {
            continue;
        };
        let data = exif.buf().get(offset..).and_then(|rest| rest.get(..length));
        if let Some(image) = data.and_then(|jpeg| decode_jpeg(jpeg, minimum, None)) {
            log::debug!("[preview] EXIF JPEG {}x{}", image.width(), image.height());
            return Some(image);
        }
    }
    None
}

/// Read bounded top-level boxes, skipping the media payload by length.
/// Reject inconsistent lengths instead of searching for magic bytes inside it.
fn canon_preview(mut bytes: &[u8]) -> Option<(&[u8], (usize, usize))> {
    for _ in 0..128 {
        let header = BoxHeader::parse(Cursor::new(bytes)).ok()?;
        let end = usize::try_from(header.size).ok()?;
        let contents = bytes.get(header.header_len as usize..end)?;
        bytes = bytes.get(end..)?;
        if header.uuid.map(|id| *id.as_bytes()) != Some(CANON_PREVIEW) {
            continue;
        }
        let nested = contents.get(8..)?;
        let preview = BoxHeader::parse(Cursor::new(nested)).ok()?;
        if preview.typ.value != *b"PRVW" {
            return None;
        }
        let descriptor =
            nested.get(preview.header_len as usize..usize::try_from(preview.size).ok()?)?;
        let width = u16::from_be_bytes(descriptor.get(6..8)?.try_into().ok()?);
        let height = u16::from_be_bytes(descriptor.get(8..10)?.try_into().ok()?);
        let size = u32::from_be_bytes(descriptor.get(12..16)?.try_into().ok()?);
        let jpeg = descriptor.get(16..)?.get(..size as usize)?;
        return Some((jpeg, (width as usize, height as usize)));
    }
    None
}

fn decode_jpeg(bytes: &[u8], minimum: u32, expected: Option<(usize, usize)>) -> Option<RgbaImage> {
    if bytes.len() > 24 * 1024 * 1024 {
        return None;
    }
    // Validate EOI separately. Zune permits an early EOI even in strict
    // mode and then fills the remaining MCU rows. With an explicit input
    // boundary it reports premature end of buffer for missing scanlines.
    let bytes = bytes.strip_suffix(&[0xff, 0xd9])?;
    let options = DecoderOptions::default()
        .set_strict_mode(true)
        .set_max_width(8192)
        .set_max_height(8192)
        .jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().ok()?;
    let (w, h) = decoder.dimensions()?;
    if expected.is_some_and(|pair| pair != (w, h))
        || w.max(h) < minimum as usize
        || w.checked_mul(h)? > 32_000_000
        || w.min(h) == 0
    {
        return None;
    }
    RgbaImage::from_raw(w as u32, h as u32, decoder.decode().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{codecs::jpeg::JpegEncoder, Rgb, RgbImage};

    fn preview() -> Vec<u8> {
        let mut jpeg = Vec::new();
        let frame = RgbImage::from_pixel(48, 32, Rgb([25, 160, 65]));
        JpegEncoder::new(&mut jpeg).encode_image(&frame).unwrap();
        let len = jpeg.len() as u32;
        let mut bytes = b"\0\0\0\x10ftypcrx \0\0\0\x01".to_vec();
        bytes.extend((56 + len).to_be_bytes());
        bytes.extend(b"uuid");
        bytes.extend(CANON_PREVIEW);
        bytes.extend(1_u64.to_be_bytes());
        bytes.extend((24 + len).to_be_bytes());
        bytes.extend(b"PRVW\0\0\0\0\0\x01\0\x30\0\x20\0\x01");
        bytes.extend(len.to_be_bytes());
        bytes.extend(jpeg);
        bytes
    }

    #[test]
    fn canon_preview_is_bounded_by_both_boxes_and_jpeg_dimensions() {
        let bytes = preview();
        let image = decode(&bytes, EmbeddedPreviewPolicy::MinSize(48)).unwrap();
        assert_eq!(image.dimensions(), (48, 32));
        assert_eq!(image.get_pixel(0, 0).0[3], 255);
        assert!(decode(&bytes, EmbeddedPreviewPolicy::MinSize(49)).is_none());
        assert!(decode(&bytes, EmbeddedPreviewPolicy::None).is_none());
        for pos in [16, 24, 48, 52, 63, 68, bytes.len() - 1] {
            let mut bad = bytes.clone();
            bad[pos] ^= 0xff;
            assert!(
                decode(&bad, EmbeddedPreviewPolicy::Any).is_none(),
                "accepted bad byte {pos}"
            );
        }
        for size in 12..bytes.len() {
            assert!(decode(&bytes[..size], EmbeddedPreviewPolicy::Any).is_none());
        }
    }

    #[test]
    fn bogus_boxes_and_truncated_scans_are_not_previews() {
        let mut bytes = preview();
        let len = bytes.len();
        bytes.drain(len - 16..len - 2);
        let len = bytes.len() as u32;
        for (pos, start) in [(16, 16), (48, 48), (68, 72)] {
            bytes[pos..pos + 4].copy_from_slice(&(len - start).to_be_bytes());
        }
        assert!(decode(&bytes, EmbeddedPreviewPolicy::Any).is_none());
        bytes[16..20].copy_from_slice(&1u32.to_be_bytes());
        bytes[24..32].fill(0xff);
        assert!(decode(&bytes, EmbeddedPreviewPolicy::Any).is_none());
    }
}
