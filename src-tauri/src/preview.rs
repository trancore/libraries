use crate::platform;
use image::{ImageFormat, ImageReader, Limits};
use std::{
    fs::{self, File},
    io::{Cursor, Read},
    path::Path,
};

const MAX_SIDE: u32 = 384;
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const TEXT_BYTES: u64 = 16 * 1024;

pub enum Preview {
    Image(Vec<u8>),
    Text(String),
    Unavailable,
}

impl Preview {
    pub fn encode(self) -> Vec<u8> {
        match self {
            Self::Image(mut bytes) => {
                bytes.insert(0, 1);
                bytes
            }
            Self::Text(text) => {
                let mut bytes = text.into_bytes();
                bytes.insert(0, 2);
                bytes
            }
            Self::Unavailable => vec![0],
        }
    }
}

pub fn load(path: &Path) -> Preview {
    let extension = path
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let result = match extension.as_str() {
        "txt" | "md" | "csv" | "tsv" | "log" | "json" | "yaml" | "yml" | "toml" | "ini" | "xml"
        | "html" | "htm" | "css" | "js" | "ts" | "rs" | "py" | "sh" | "sql" | "vue" | "rst"
        | "c" | "cpp" | "h" | "go" | "java" => text_preview(path).map(Preview::Text),
        "pdf" if within_file_limit(path) => {
            platform::pdf_thumbnail(path, MAX_SIDE).map(Preview::Image)
        }
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "tif" | "tiff" | "webp"
            if within_file_limit(path) =>
        {
            image_preview(path).map(Preview::Image)
        }
        _ => None,
    };
    result.unwrap_or(Preview::Unavailable)
}

fn within_file_limit(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.len() <= MAX_FILE_BYTES)
}

fn image_preview(path: &Path) -> Option<Vec<u8>> {
    let mut reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    use image::ImageDecoder;
    if decoder.total_bytes() > 128 * 1024 * 1024 {
        return None;
    }
    let orientation = decoder.orientation().ok();
    let mut thumbnail = image::DynamicImage::from_decoder(decoder)
        .ok()?
        .thumbnail(MAX_SIDE, MAX_SIDE);
    if let Some(orientation) = orientation {
        thumbnail.apply_orientation(orientation);
    }
    let mut bytes = Cursor::new(Vec::new());
    thumbnail.write_to(&mut bytes, ImageFormat::Png).ok()?;
    Some(bytes.into_inner())
}

fn text_preview(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(TEXT_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    let text = if let Some(bytes) = bytes.strip_prefix(&[0xff, 0xfe]) {
        let wide = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect::<Vec<_>>();
        String::from_utf16_lossy(&wide)
    } else if let Some(bytes) = bytes.strip_prefix(&[0xfe, 0xff]) {
        let wide = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect::<Vec<_>>();
        String::from_utf16_lossy(&wide)
    } else {
        let utf8 = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
        match std::str::from_utf8(utf8) {
            Ok(text) => text.to_owned(),
            Err(failure) if failure.error_len().is_none() => {
                std::str::from_utf8(&utf8[..failure.valid_up_to()])
                    .ok()?
                    .to_owned()
            }
            Err(_) => return None,
        }
    };
    if text
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
    {
        return None;
    }
    let snippet = text
        .lines()
        .take(6)
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(480)
        .collect::<String>();
    (!snippet.trim().is_empty()).then_some(snippet)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_preview_is_bounded_and_binary_files_fall_back() {
        let dir = tempfile::tempdir().unwrap();
        let text = dir.path().join("example.txt");
        fs::write(&text, "一\n二\n三\n四\n五\n六\n七").unwrap();
        match load(&text) {
            Preview::Text(snippet) => assert_eq!(snippet, "一\n二\n三\n四\n五\n六"),
            _ => panic!("expected text"),
        }
        fs::write(&text, b"binary\0file").unwrap();
        assert!(matches!(load(&text), Preview::Unavailable));
    }

    #[test]
    fn damaged_pdf_and_unknown_type_fall_back() {
        let dir = tempfile::tempdir().unwrap();
        let pdf = dir.path().join("invalid.pdf");
        fs::write(&pdf, b"not a PDF").unwrap();
        assert!(matches!(load(&pdf), Preview::Unavailable));
        assert!(matches!(
            load(&dir.path().join("unknown.zip")),
            Preview::Unavailable
        ));
    }
}
