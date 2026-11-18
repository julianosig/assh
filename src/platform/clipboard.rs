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
    NSImage, NSPasteboard, NSPasteboardItem, NSPasteboardType, NSPasteboardTypeFileURL,
    NSPasteboardTypePNG, NSPasteboardTypeString,
};
use objc2_foundation::{NSArray, NSData, NSString, NSURL};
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
}
