//! Lane A — macOS Accessibility queries on the system-wide focused element.

use std::ffi::c_void;
use std::ptr::NonNull;

use objc2_app_kit::NSWorkspace;
use objc2_application_services::{AXError, AXIsProcessTrusted, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{CFNumber, CFRange, CFRetained, CFString, CFType, CGRect};
use objc2_core_graphics::CGEvent;

use crate::capture::pipeline::FocusedTextAccess;
use crate::capture::sentence::{
    Utf16Range, context_window_around_selection, sentence_around_selection_in_window,
    sentence_around_utf16_range,
};
use crate::domain::{CaptureError, ScreenRect};
use crate::privacy::is_secure_text_field_role;

// Accessibility attribute names (AXAttributeConstants.h).
const ATTR_FOCUSED_UI_ELEMENT: &str = "AXFocusedUIElement";
const ATTR_ROLE: &str = "AXRole";
const ATTR_SUBROLE: &str = "AXSubrole";
const ATTR_SELECTED_TEXT: &str = "AXSelectedText";
const ATTR_SELECTED_TEXT_RANGE: &str = "AXSelectedTextRange";
const ATTR_VALUE: &str = "AXValue";
const ATTR_NUMBER_OF_CHARACTERS: &str = "AXNumberOfCharacters";
const PARAM_STRING_FOR_RANGE: &str = "AXStringForRange";
const PARAM_BOUNDS_FOR_RANGE: &str = "AXBoundsForRange";

/// Max time one AX call may block on an unresponsive app (default is ~6 s).
const AX_MESSAGING_TIMEOUT_SECONDS: f32 = 0.25;
/// UTF-16 units fetched on each side of the selection to find its sentence.
const CONTEXT_WINDOW_MARGIN_UTF16: usize = 1000;
/// Value of `CaptureError::PermissionMissing` for the Accessibility permission.
const ACCESSIBILITY_PERMISSION: &str = "accessibility";

/// `FocusedTextAccess` over the macOS Accessibility API (stateless: re-queries focus each call).
pub struct MacFocusedTextAccess;

impl FocusedTextAccess for MacFocusedTextAccess {
    /// Both AX reads and the simulated Cmd+C need the Accessibility permission.
    fn ensure_capture_permissions(&self) -> Result<(), CaptureError> {
        // SAFETY: plain query without arguments.
        if unsafe { AXIsProcessTrusted() } {
            Ok(())
        } else {
            Err(CaptureError::PermissionMissing(ACCESSIBILITY_PERMISSION.into()))
        }
    }

    /// Bundle id of the frontmost app (localized name as a fallback).
    fn frontmost_app_identifier(&self) -> Option<String> {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        app.bundleIdentifier()
            .or_else(|| app.localizedName())
            .map(|identifier| identifier.to_string())
    }

    /// `AXSecureTextField` role or subrole on the focused element.
    fn focused_field_is_password(&self) -> bool {
        focused_element().is_some_and(|element| element_is_secure_text_field(&element))
    }

    /// `AXSelectedText` of the focused element.
    fn selected_text(&self) -> Option<String> {
        copy_string_attribute(&*focused_element()?, ATTR_SELECTED_TEXT)
    }

    /// Sentence around `AXSelectedTextRange` inside the element's text.
    fn selection_context(&self) -> Option<String> {
        read_sentence_around_selection(&*focused_element()?)
    }

    /// `AXBoundsForRange` of the selected range (top-left origin, points = logical pixels).
    fn selection_bounds(&self) -> Option<ScreenRect> {
        read_selection_bounds(&*focused_element()?)
    }

    /// Current mouse location in global top-left-origin points.
    fn cursor_position(&self) -> Option<(f64, f64)> {
        let event = CGEvent::new(None)?;
        let location = CGEvent::location(Some(&event));
        Some((location.x, location.y))
    }
}

/// System-wide focused UI element, with a bounded messaging timeout.
fn focused_element() -> Option<CFRetained<AXUIElement>> {
    // SAFETY: creating the system-wide element has no preconditions.
    let system_wide = unsafe { AXUIElement::new_system_wide() };
    // On the system-wide element this sets the timeout for every AX call of the process.
    // SAFETY: valid element; failure only keeps the default timeout.
    let _ = unsafe { system_wide.set_messaging_timeout(AX_MESSAGING_TIMEOUT_SECONDS) };
    copy_attribute(&system_wide, ATTR_FOCUSED_UI_ELEMENT)?
        .downcast::<AXUIElement>()
        .ok()
}

/// True when the element is a password field.
fn element_is_secure_text_field(element: &AXUIElement) -> bool {
    let role = copy_string_attribute(element, ATTR_ROLE);
    let subrole = copy_string_attribute(element, ATTR_SUBROLE);
    is_secure_text_field_role(role.as_deref(), subrole.as_deref())
}

/// Copies one attribute value; `None` on any AX error or missing value.
fn copy_attribute(element: &AXUIElement, attribute: &'static str) -> Option<CFRetained<CFType>> {
    let name = CFString::from_static_str(attribute);
    let mut value: *const CFType = std::ptr::null();
    // SAFETY: `value` is a valid out-pointer; on success it holds a +1 reference.
    let error = unsafe { element.copy_attribute_value(&name, NonNull::from(&mut value)) };
    take_copied_value(error, value)
}

/// Copies one parameterized attribute value; `None` on any AX error.
fn copy_parameterized_attribute(
    element: &AXUIElement,
    attribute: &'static str,
    parameter: &CFType,
) -> Option<CFRetained<CFType>> {
    let name = CFString::from_static_str(attribute);
    let mut value: *const CFType = std::ptr::null();
    // SAFETY: `parameter` matches what the attribute expects (an AXValue range); out-pointer valid.
    let error = unsafe {
        element.copy_parameterized_attribute_value(&name, parameter, NonNull::from(&mut value))
    };
    take_copied_value(error, value)
}

/// Takes ownership of a value returned by an AX "Copy" function.
fn take_copied_value(error: AXError, value: *const CFType) -> Option<CFRetained<CFType>> {
    if error != AXError::Success {
        return None;
    }
    let value = NonNull::new(value.cast_mut())?;
    // SAFETY: AX "Copy" functions return a +1 retained object we now own.
    Some(unsafe { CFRetained::from_raw(value) })
}

/// String attribute value, `None` when absent or not a string.
fn copy_string_attribute(element: &AXUIElement, attribute: &'static str) -> Option<String> {
    let value = copy_attribute(element, attribute)?.downcast::<CFString>().ok()?;
    Some(value.to_string())
}

/// Selected range in UTF-16 units.
fn read_selected_range(element: &AXUIElement) -> Option<Utf16Range> {
    let value = copy_attribute(element, ATTR_SELECTED_TEXT_RANGE)?.downcast::<AXValue>().ok()?;
    let range = decode_ax_value(&value, AXValueType::CFRange, CFRange { location: 0, length: 0 })?;
    Utf16Range::from_signed(range.location as i64, range.length as i64)
}

/// Total text length in UTF-16 units (`AXNumberOfCharacters`).
fn read_character_count(element: &AXUIElement) -> Option<usize> {
    let count = copy_attribute(element, ATTR_NUMBER_OF_CHARACTERS)?.downcast::<CFNumber>().ok()?;
    usize::try_from(count.as_i64()?).ok()
}

/// Sentence around the selection: from a window of the text when the element supports
/// `AXStringForRange`, otherwise from the full `AXValue`.
fn read_sentence_around_selection(element: &AXUIElement) -> Option<String> {
    let selection = read_selected_range(element)?;
    read_character_count(element)
        .and_then(|total| sentence_from_text_window(element, selection, total))
        .or_else(|| sentence_from_full_value(element, selection))
}

/// Fetches only `CONTEXT_WINDOW_MARGIN_UTF16` units around the selection.
fn sentence_from_text_window(
    element: &AXUIElement,
    selection: Utf16Range,
    total_length: usize,
) -> Option<String> {
    let window = context_window_around_selection(selection, total_length, CONTEXT_WINDOW_MARGIN_UTF16);
    let window_text = copy_string_for_range(element, window)?;
    sentence_around_selection_in_window(&window_text, window, selection)
}

/// Reads the whole `AXValue` string and extracts the sentence.
fn sentence_from_full_value(element: &AXUIElement, selection: Utf16Range) -> Option<String> {
    let text = copy_string_attribute(element, ATTR_VALUE)?;
    sentence_around_utf16_range(&text, selection.start, selection.length)
}

/// `AXStringForRange` for the given range.
fn copy_string_for_range(element: &AXUIElement, range: Utf16Range) -> Option<String> {
    let parameter = encode_cf_range(range)?;
    let value = copy_parameterized_attribute(element, PARAM_STRING_FOR_RANGE, cf_type_of(&parameter))?;
    Some(value.downcast::<CFString>().ok()?.to_string())
}

/// `AXBoundsForRange` of the selected range, as a `ScreenRect`.
fn read_selection_bounds(element: &AXUIElement) -> Option<ScreenRect> {
    let parameter = encode_cf_range(read_selected_range(element)?)?;
    let value = copy_parameterized_attribute(element, PARAM_BOUNDS_FOR_RANGE, cf_type_of(&parameter))?
        .downcast::<AXValue>()
        .ok()?;
    let rect = decode_ax_value(&value, AXValueType::CGRect, CGRect::default())?;
    Some(ScreenRect {
        x: rect.origin.x,
        y: rect.origin.y,
        width: rect.size.width,
        height: rect.size.height,
    })
}

/// Wraps a UTF-16 range in an `AXValue` (`CFRange`), the parameter AX range attributes expect.
fn encode_cf_range(range: Utf16Range) -> Option<CFRetained<AXValue>> {
    let mut cf_range = CFRange {
        location: isize::try_from(range.start).ok()?,
        length: isize::try_from(range.length).ok()?,
    };
    // SAFETY: the pointer targets a live `CFRange`, matching `AXValueType::CFRange`.
    unsafe { AXValue::new(AXValueType::CFRange, NonNull::from(&mut cf_range).cast::<c_void>()) }
}

/// Decodes an `AXValue` of `kind` into `T`; the caller pairs `T` with the matching kind.
fn decode_ax_value<T>(value: &AXValue, kind: AXValueType, mut decoded: T) -> Option<T> {
    // SAFETY: `decoded` is a live `T`, and every caller passes the `T` matching `kind`.
    let ok = unsafe { value.value(kind, NonNull::from(&mut decoded).cast::<c_void>()) };
    ok.then_some(decoded)
}

/// Views an `AXValue` as the generic `CFType` AX parameter.
fn cf_type_of(value: &AXValue) -> &CFType {
    value.as_ref()
}
