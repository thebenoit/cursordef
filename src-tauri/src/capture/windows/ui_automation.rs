//! Lane A — Windows UI Automation queries on the focused element (TextPattern selection,
//! enclosing paragraph, bounding rectangles, IsPassword).

use std::ffi::c_void;

use ::windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, SAFEARRAY};
use ::windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound,
    SafeArrayUnaccessData,
};
use ::windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationTextRange, TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start,
    TextUnit_Paragraph, UIA_TextPatternId,
};

use crate::capture::pipeline::FocusedTextAccess;
use crate::capture::sentence::sentence_around_utf16_range;
use crate::capture::windows::com::ComApartment;
use crate::capture::windows::foreground::{
    foreground_process_exe_name, logical_cursor_position, scale_factor_at_physical_point,
};
use crate::capture::windows_logic::{physical_rect_to_logical, union_of_bounding_rectangles};
use crate::domain::{CaptureError, ScreenRect};

/// Bound on the selected text transferred from the target app (UTF-16 units). Anything
/// this long is far over `MAX_SELECTION_WORDS` and gets rejected downstream anyway.
const MAX_SELECTION_TEXT_UTF16: i32 = 10_000;
/// Bound on the paragraph text transferred to find the sentence (UTF-16 units).
const MAX_PARAGRAPH_TEXT_UTF16: i32 = 20_000;

/// `FocusedTextAccess` over UI Automation (stateless: re-queries focus each call).
pub struct WindowsFocusedTextAccess;

impl FocusedTextAccess for WindowsFocusedTextAccess {
    /// Windows has no capture permission gate for UIA or `SendInput`.
    fn ensure_capture_permissions(&self) -> Result<(), CaptureError> {
        Ok(())
    }

    /// Exe name of the foreground process.
    fn frontmost_app_identifier(&self) -> Option<String> {
        foreground_process_exe_name()
    }

    /// UIA `IsPassword` of the focused element (false when it cannot be read).
    fn focused_field_is_password(&self) -> bool {
        with_focused_element(element_is_password).unwrap_or(false)
    }

    /// Text of the first selection range.
    fn selected_text(&self) -> Option<String> {
        with_selection_range(|selection| range_text(selection, MAX_SELECTION_TEXT_UTF16))
    }

    /// Sentence around the selection inside its enclosing paragraph.
    fn selection_context(&self) -> Option<String> {
        with_selection_range(sentence_around_selection)
    }

    /// Union of the selection's line rectangles, in logical pixels.
    fn selection_bounds(&self) -> Option<ScreenRect> {
        with_selection_range(logical_selection_bounds)
    }

    /// Cursor position in logical pixels.
    fn cursor_position(&self) -> Option<(f64, f64)> {
        logical_cursor_position()
    }
}

/// Runs `read` on the focused element inside a COM apartment.
/// COM objects are dropped before the apartment guard (reverse declaration order).
fn with_focused_element<T>(read: impl FnOnce(&IUIAutomationElement) -> Option<T>) -> Option<T> {
    let _apartment = ComApartment::enter()?;
    // SAFETY: COM is initialized on this thread for the guard's lifetime.
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok()?;
    // SAFETY: valid automation object.
    let element = unsafe { automation.GetFocusedElement() }.ok()?;
    read(&element)
}

/// Runs `read` on the first TextPattern selection range of the focused element.
fn with_selection_range<T>(read: impl FnOnce(&IUIAutomationTextRange) -> Option<T>) -> Option<T> {
    with_focused_element(|element| read(&first_selection_range(element)?))
}

/// UIA `CurrentIsPassword`.
fn element_is_password(element: &IUIAutomationElement) -> Option<bool> {
    // SAFETY: valid element.
    unsafe { element.CurrentIsPassword() }.ok().map(|is_password| is_password.as_bool())
}

/// First range of `TextPattern.GetSelection`, `None` when the element has no text pattern.
fn first_selection_range(element: &IUIAutomationElement) -> Option<IUIAutomationTextRange> {
    // SAFETY: valid element; unsupported patterns surface as errors.
    let pattern: IUIAutomationTextPattern =
        unsafe { element.GetCurrentPatternAs(UIA_TextPatternId) }.ok()?;
    // SAFETY: valid pattern.
    let ranges = unsafe { pattern.GetSelection() }.ok()?;
    // SAFETY: valid range array.
    if unsafe { ranges.Length() }.ok()? < 1 {
        return None;
    }
    // SAFETY: index 0 exists (checked above).
    unsafe { ranges.GetElement(0) }.ok()
}

/// Text of a range, bounded to `max_length` UTF-16 units (lone surrogates become U+FFFD).
fn range_text(range: &IUIAutomationTextRange, max_length: i32) -> Option<String> {
    // SAFETY: valid range.
    let text = unsafe { range.GetText(max_length) }.ok()?;
    // `BSTR` derefs to its UTF-16 units; lossy decoding keeps a malformed string usable.
    Some(String::from_utf16_lossy(&text))
}

/// Sentence containing the selection: offsets are measured inside the enclosing paragraph
/// (UIA has no sentence unit), then the shared sentence splitter does the rest.
fn sentence_around_selection(selection: &IUIAutomationTextRange) -> Option<String> {
    let paragraph = enclosing_paragraph(selection)?;
    let prefix = paragraph_prefix_before_selection(&paragraph, selection)?;
    let paragraph_text = range_text(&paragraph, MAX_PARAGRAPH_TEXT_UTF16)?;
    let selection_start = range_text(&prefix, MAX_PARAGRAPH_TEXT_UTF16)?.encode_utf16().count();
    let selection_length = range_text(selection, MAX_SELECTION_TEXT_UTF16)?.encode_utf16().count();
    sentence_around_utf16_range(&paragraph_text, selection_start, selection_length)
}

/// Copy of the selection expanded to its paragraph.
fn enclosing_paragraph(selection: &IUIAutomationTextRange) -> Option<IUIAutomationTextRange> {
    // SAFETY: valid range; `Clone` returns an independent range.
    let paragraph = unsafe { selection.Clone() }.ok()?;
    // SAFETY: valid range.
    unsafe { paragraph.ExpandToEnclosingUnit(TextUnit_Paragraph) }.ok()?;
    Some(paragraph)
}

/// Range from the paragraph start to the selection start (its length = selection offset).
fn paragraph_prefix_before_selection(
    paragraph: &IUIAutomationTextRange,
    selection: &IUIAutomationTextRange,
) -> Option<IUIAutomationTextRange> {
    // SAFETY: valid range.
    let prefix = unsafe { paragraph.Clone() }.ok()?;
    // SAFETY: both ranges belong to the same text provider.
    unsafe {
        prefix.MoveEndpointByRange(TextPatternRangeEndpoint_End, selection, TextPatternRangeEndpoint_Start)
    }
    .ok()?;
    Some(prefix)
}

/// Selection rectangle converted from physical to logical pixels of its monitor.
fn logical_selection_bounds(selection: &IUIAutomationTextRange) -> Option<ScreenRect> {
    // SAFETY: valid range; the returned SAFEARRAY is ours to destroy.
    let array = unsafe { selection.GetBoundingRectangles() }.ok()?;
    let physical = union_of_bounding_rectangles(&take_f64_safe_array(array))?;
    let center_x = physical.x + physical.width / 2.0;
    let center_y = physical.y + physical.height / 2.0;
    Some(physical_rect_to_logical(physical, scale_factor_at_physical_point(center_x, center_y)))
}

/// Copies a one-dimensional SAFEARRAY of doubles, then destroys it.
fn take_f64_safe_array(array: *mut SAFEARRAY) -> Vec<f64> {
    if array.is_null() {
        return Vec::new();
    }
    let values = copy_f64_safe_array(array).unwrap_or_default();
    // SAFETY: the caller transferred ownership of `array`.
    let _ = unsafe { SafeArrayDestroy(array) };
    values
}

/// Reads every element of a one-dimensional SAFEARRAY of doubles.
fn copy_f64_safe_array(array: *const SAFEARRAY) -> Option<Vec<f64>> {
    // SAFETY: `array` is a valid one-dimensional SAFEARRAY.
    let lower = unsafe { SafeArrayGetLBound(array, 1) }.ok()?;
    // SAFETY: same array.
    let upper = unsafe { SafeArrayGetUBound(array, 1) }.ok()?;
    // An empty array reports upper = lower - 1.
    let count = usize::try_from(i64::from(upper) - i64::from(lower) + 1).ok()?;
    let mut data: *mut c_void = std::ptr::null_mut();
    // SAFETY: `data` is a valid out-pointer; balanced by `SafeArrayUnaccessData`.
    unsafe { SafeArrayAccessData(array, &mut data) }.ok()?;
    let values = if data.is_null() || count == 0 {
        Vec::new()
    } else {
        // SAFETY: the array holds `count` doubles starting at `data` while accessed.
        unsafe { std::slice::from_raw_parts(data as *const f64, count) }.to_vec()
    };
    // SAFETY: balances the access above.
    let _ = unsafe { SafeArrayUnaccessData(array) };
    Some(values)
}
