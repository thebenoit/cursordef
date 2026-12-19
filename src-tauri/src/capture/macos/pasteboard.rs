//! Lane A — macOS `NSPasteboard` backend for the clipboard guard: change counter,
//! save/restore of every item and type, plain-text read, Cmd+C.

use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeString, NSPasteboardWriting};
use objc2_foundation::{NSArray, NSData, NSString};

use crate::capture::clipboard_guard::{ChangeCount, ClipboardBackend, ClipboardError};
use crate::capture::macos::keyboard::{send_command_c, wait_until_modifiers_released};

/// One pasteboard type (UTI) and its raw bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedPasteboardType {
    pub type_identifier: String,
    pub bytes: Vec<u8>,
}

/// Every item of the pasteboard with all of its types (empty = empty pasteboard).
pub type PasteboardSnapshot = Vec<Vec<SavedPasteboardType>>;

/// Stateless backend over `NSPasteboard.generalPasteboard`.
pub struct MacPasteboardBackend;

impl ClipboardBackend for MacPasteboardBackend {
    type Snapshot = PasteboardSnapshot;

    /// Polls the modifier keys until released.
    fn wait_until_modifiers_released(&self, timeout: Duration) -> bool {
        wait_until_modifiers_released(timeout)
    }

    /// `NSPasteboard.changeCount`.
    fn change_count(&self) -> Result<ChangeCount, ClipboardError> {
        Ok(NSPasteboard::generalPasteboard().changeCount() as ChangeCount)
    }

    /// Copies the bytes of every type of every item.
    fn save_all_formats(&self) -> Result<Self::Snapshot, ClipboardError> {
        let pasteboard = NSPasteboard::generalPasteboard();
        // `None` means no items: an empty pasteboard is a valid snapshot.
        let Some(items) = pasteboard.pasteboardItems() else {
            return Ok(Vec::new());
        };
        Ok(items.iter().map(|item| save_pasteboard_item(&item)).collect())
    }

    /// Posts Cmd+C.
    fn send_copy_shortcut(&self) -> Result<(), ClipboardError> {
        send_command_c()
    }

    /// Reads `public.utf8-plain-text`.
    fn read_text(&self) -> Result<Option<String>, ClipboardError> {
        let pasteboard = NSPasteboard::generalPasteboard();
        // SAFETY: `NSPasteboardTypeString` is an immutable AppKit constant.
        let text_type = unsafe { NSPasteboardTypeString };
        Ok(pasteboard.stringForType(text_type).map(|text| text.to_string()))
    }

    /// Clears the pasteboard and writes every saved item back.
    fn restore_formats(&self, snapshot: Self::Snapshot) -> Result<(), ClipboardError> {
        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();
        // The user's pasteboard was empty: clearing is the full restore.
        if snapshot.is_empty() {
            return Ok(());
        }
        let items = build_pasteboard_writers(&snapshot);
        if pasteboard.writeObjects(&NSArray::from_retained_slice(&items)) {
            Ok(())
        } else {
            Err(ClipboardError("NSPasteboard writeObjects failed".into()))
        }
    }
}

/// Saves all types of one item; types whose data cannot be read (lazy providers that
/// fail) are skipped rather than failing the whole snapshot.
fn save_pasteboard_item(item: &NSPasteboardItem) -> Vec<SavedPasteboardType> {
    item.types()
        .iter()
        .filter_map(|type_identifier| {
            let data = item.dataForType(&type_identifier)?;
            Some(SavedPasteboardType {
                type_identifier: type_identifier.to_string(),
                bytes: data.to_vec(),
            })
        })
        .collect()
}

/// Rebuilds `NSPasteboardItem`s from a snapshot, ready for `writeObjects`.
fn build_pasteboard_writers(
    snapshot: &PasteboardSnapshot,
) -> Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> {
    snapshot
        .iter()
        .map(|saved_item| ProtocolObject::from_retained(build_pasteboard_item(saved_item)))
        .collect()
}

/// Creates one item holding every saved type.
fn build_pasteboard_item(saved_types: &[SavedPasteboardType]) -> Retained<NSPasteboardItem> {
    let item = NSPasteboardItem::new();
    for saved in saved_types {
        let data = NSData::with_bytes(&saved.bytes);
        let type_identifier = NSString::from_str(&saved.type_identifier);
        // A rejected type is dropped; the other types of the item are still restored.
        let _ = item.setData_forType(&data, &type_identifier);
    }
    item
}
