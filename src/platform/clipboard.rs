//! Native macOS clipboard; tests use a private NSPasteboard, never the user's clipboard.
use crate::i18n;
use anyhow::{Context, Result, bail};
use clipboard_rs::common::{RustImage, RustImageData};
use objc2::{
    ClassType,
    rc::{Retained, autoreleasepool},
    runtime::ProtocolObject,
};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSPasteboard, NSPasteboardItem,
    NSPasteboardType, NSPasteboardTypeFileURL, NSPasteboardTypePNG, NSPasteboardTypeString,
};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSString, NSURL};
use std::path::Path;
use unicode_normalization::UnicodeNormalization;

fn png_type() -> &'static NSPasteboardType {
    // SAFETY: AppKit defines this as an immutable constant that is initialised
    // when the framework loads.
    unsafe { NSPasteboardTypePNG }
}
fn string_type() -> &'static NSPasteboardType {
    // SAFETY: as for `png_type`.
    unsafe { NSPasteboardTypeString }
}
fn file_url_type() -> &'static NSPasteboardType {
    // SAFETY: as for `png_type`.
    unsafe { NSPasteboardTypeFileURL }
}

pub struct Clipboard {
    board: Retained<NSPasteboard>,
    clear_on_drop: bool,
}
impl Clipboard {
    pub fn general() -> Self {
        Self {
            board: NSPasteboard::generalPasteboard(),
            clear_on_drop: false,
        }
    }
    #[cfg(test)]
    pub fn private() -> Self {
        Self {
            board: NSPasteboard::pasteboardWithUniqueName(),
            clear_on_drop: true,
        }
    }
    pub fn files(&self) -> Result<Vec<String>> {
        autoreleasepool(|_| {
            let classes = NSArray::arrayWithObject(NSURL::class());
            // SAFETY: `classes` contains only class objects, as the method
            // requires, and no reading options are passed.
            let objects = unsafe { self.board.readObjectsForClasses_options(&classes, None) };
            let objects = objects.context(i18n::t().os.clipboard_no_files)?;
            let files = objects
                .iter()
                .filter_map(|item| item.downcast::<NSURL>().ok())
                .filter(|url| url.isFileURL())
                .filter_map(|url| url.path())
                .map(|path| path.to_string().nfc().collect::<String>())
                .collect::<Vec<_>>();
            if files.is_empty() {
                bail!(i18n::t().os.clipboard_no_files);
            }
            Ok(files)
        })
    }
    /// The image on the clipboard as PNG. A PNG goes on byte for byte, as
    /// the app that copied it compressed it, once it is known to decode:
    /// encoding it again costs time and, with the fast encoder, often
    /// doubles its size, and so the upload. Metadata it carries, such as
    /// its colour profile, goes along. Any other image is converted by
    /// AppKit, which keeps its bit depth.
    pub fn png(&self) -> Result<Vec<u8>> {
        const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
        if let Some(bytes) =
            autoreleasepool(|_| self.board.dataForType(png_type()).map(|data| data.to_vec()))
            && bytes.starts_with(SIGNATURE)
        {
            RustImageData::from_bytes(&bytes).map_err(|e| anyhow::anyhow!("PNG: {e}"))?;
            return Ok(bytes);
        }
        autoreleasepool(|_| {
            use objc2::AllocAnyThread;
            let image = NSImage::initWithPasteboard(NSImage::alloc(), &self.board)
                .context(i18n::t().os.clipboard_no_image)?;
            let tiff = image
                .TIFFRepresentation()
                .context(i18n::t().os.clipboard_no_image_data)?;
            let bitmap = NSBitmapImageRep::imageRepWithData(&tiff)
                .context(i18n::t().os.clipboard_no_image_data)?;
            // SAFETY: an empty dictionary holds no value of a wrong type for
            // any property key.
            let png = unsafe {
                bitmap.representationUsingType_properties(
                    NSBitmapImageFileType::PNG,
                    &NSDictionary::new(),
                )
            }
            .context(i18n::t().os.clipboard_no_image_data)?;
            Ok(png.to_vec())
        })
    }
    #[cfg(test)]
    pub fn image(&self) -> Result<RustImageData> {
        autoreleasepool(|_| {
            if let Some(data) = self.board.dataForType(png_type()) {
                return RustImageData::from_bytes(&data.to_vec())
                    .map_err(|e| anyhow::anyhow!("PNG: {e}"));
            }
            use objc2::AllocAnyThread;
            let image = NSImage::initWithPasteboard(NSImage::alloc(), &self.board)
                .context(i18n::t().os.clipboard_no_image)?;
            let data = image
                .TIFFRepresentation()
                .context(i18n::t().os.clipboard_no_image_data)?;
            RustImageData::from_bytes(&data.to_vec())
                .map_err(|e| anyhow::anyhow!((i18n::t().os.image_error)(&e.to_string())))
        })
    }
    pub fn text(&self) -> Result<String> {
        self.board
            .stringForType(string_type())
            .map(|text| text.to_string())
            .context(i18n::t().os.clipboard_no_text)
    }
    pub fn set_download(&self, path: &Path) -> Result<()> {
        autoreleasepool(|_| {
            let item = NSPasteboardItem::new();
            let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
            let url = url.absoluteString().context(i18n::t().os.url_invalid)?;
            if !item.setString_forType(&url, file_url_type()) {
                bail!(i18n::t().os.clipboard_rejected_url);
            }
            if let Ok(image) = RustImageData::from_path(&path.to_string_lossy()) {
                let png = image.to_png().map_err(|e| anyhow::anyhow!("PNG: {e}"))?;
                let data = NSData::with_bytes(png.get_bytes());
                if !item.setData_forType(&data, png_type()) {
                    bail!(i18n::t().os.clipboard_rejected_image);
                }
            }
            self.write_item(item)
        })
    }
    fn write_item(&self, item: Retained<NSPasteboardItem>) -> Result<()> {
        self.board.clearContents();
        if !self.board.writeObjects(&NSArray::from_retained_slice(&[
            ProtocolObject::from_retained(item),
        ])) {
            bail!(i18n::t().os.clipboard_rejected_content);
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn set_image(&self, bytes: &[u8]) -> Result<()> {
        let item = NSPasteboardItem::new();
        if !item.setData_forType(&NSData::with_bytes(bytes), png_type()) {
            bail!(i18n::t().os.clipboard_rejected_png);
        }
        self.write_item(item)
    }
    /// Puts the image `png` on the clipboard as TIFF only, as some apps
    /// copy images.
    #[cfg(test)]
    pub fn set_tiff_of(&self, png: &[u8]) -> Result<()> {
        use objc2::AllocAnyThread;
        let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(png))
            .context(i18n::t().os.clipboard_no_image)?;
        let tiff = image
            .TIFFRepresentation()
            .context(i18n::t().os.clipboard_no_image_data)?;
        let item = NSPasteboardItem::new();
        // SAFETY: as for `png_type`.
        if !item.setData_forType(&tiff, unsafe { objc2_app_kit::NSPasteboardTypeTIFF }) {
            bail!(i18n::t().os.clipboard_rejected_png);
        }
        self.write_item(item)
    }
}
impl Drop for Clipboard {
    fn drop(&mut self) {
        if self.clear_on_drop {
            self.board.clearContents();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_private_clipboard_reads_image_and_file_representations() {
        let board = Clipboard::private();
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("imagem com espaço.png");
        std::fs::write(&image, include_bytes!("../../tests/fixtures/pixel.png")).unwrap();
        board
            .set_image(include_bytes!("../../tests/fixtures/pixel.png"))
            .unwrap();
        assert!(board.files().is_err());
        let original = board.image().unwrap().to_rgba8().unwrap();
        assert_eq!(original.dimensions(), (3, 2));
        board.set_download(&image).unwrap();
        assert_eq!(board.files().unwrap(), [image.to_string_lossy()]);
        assert_eq!(
            board.image().unwrap().to_rgba8().unwrap().as_raw(),
            original.as_raw()
        );
        let file = dir.path().join("arquivo com espaços.bin");
        std::fs::write(&file, b"\0\xffhello").unwrap();
        board.set_download(&file).unwrap();
        assert_eq!(board.files().unwrap(), [file.to_string_lossy()]);
        assert!(board.image().is_err());
    }
    #[test]
    fn a_png_is_pasted_byte_for_byte_and_other_images_become_one() {
        let fixture = include_bytes!("../../tests/fixtures/pixel.png");
        let board = Clipboard::private();
        board.set_image(fixture).unwrap();
        assert_eq!(board.png().unwrap(), fixture);
        let pixels = |png: &[u8]| {
            RustImageData::from_bytes(png)
                .unwrap()
                .to_rgba8()
                .unwrap()
                .into_raw()
        };
        board.set_tiff_of(fixture).unwrap();
        let converted = board.png().unwrap();
        assert!(converted.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(pixels(&converted), pixels(fixture));
        // Something that only claims to be a PNG is refused.
        board.set_image(&fixture[..fixture.len() / 2]).unwrap();
        assert!(board.png().is_err());
        // A deeper image keeps its depth: the PNG header says 16 bits.
        let deep = include_bytes!("../../tests/fixtures/pixel16.png");
        board.set_tiff_of(deep).unwrap();
        let converted = board.png().unwrap();
        assert!(converted.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(converted[24], 16, "bit depth");
    }
}
