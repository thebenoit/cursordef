//! Lane A — Windows OCR backend: GDI screenshot of a screen region + Windows.Media.Ocr.
//! Only recognized text lines leave this module; the pixels are dropped right away.

use std::ffi::c_void;

use ::windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use ::windows::Media::Ocr::{OcrEngine, OcrResult};
use ::windows::Storage::Streams::DataWriter;
use ::windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC, HGDIOBJ, ROP_CODE,
    ReleaseDC, SRCCOPY, SelectObject,
};

use crate::capture::ocr::{OcrError, ScreenTextRecognizer, ensure_capturable_region};
use crate::capture::windows::com::ComApartment;
use crate::capture::windows::foreground::scale_factor_under_cursor;
use crate::capture::windows_logic::{
    PhysicalPixelBox, bgra_byte_len, clamp_box_to_max_dimension, force_opaque_bgra,
    logical_region_to_physical_box,
};
use crate::domain::ScreenRect;

/// Image side limit used when `OcrEngine::MaxImageDimension` cannot be read.
const FALLBACK_MAX_OCR_DIMENSION: u32 = 2600;

/// `ScreenTextRecognizer` over a GDI screenshot + `OcrEngine` (stateless).
pub struct WindowsMediaTextRecognizer;

impl ScreenTextRecognizer for WindowsMediaTextRecognizer {
    /// Screenshots `region` (logical pixels) and returns its lines in reading order.
    /// COM objects are dropped before the apartment guard (reverse declaration order).
    fn recognize_lines(&self, region: ScreenRect) -> Result<Vec<String>, OcrError> {
        ensure_capturable_region(&region)?;
        // WinRT needs COM on this worker thread; the MTA lets `join()` block safely.
        let _apartment = ComApartment::enter().ok_or(OcrError::Unavailable)?;
        let engine = create_ocr_engine()?;
        let area = physical_capture_box(region)?;
        let pixels = capture_screen_bgra(area)?;
        let bitmap = software_bitmap_from_bgra(&pixels, area).map_err(winrt_failure)?;
        recognize_bitmap_lines(&engine, &bitmap).map_err(winrt_failure)
    }
}

/// Builds an OCR failure from a message.
fn capture_failure(message: &str) -> OcrError {
    OcrError::RecognitionFailed(message.to_string())
}

/// Maps a WinRT/Win32 error to an OCR failure.
fn winrt_failure(error: ::windows::core::Error) -> OcrError {
    OcrError::RecognitionFailed(error.to_string())
}

/// OCR engine for the user's profile languages; `Unavailable` when no language pack matches.
fn create_ocr_engine() -> Result<OcrEngine, OcrError> {
    OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| OcrError::Unavailable)
}

/// Physical pixels to capture. The region's own monitor is unknown in logical space, so the
/// monitor under the cursor (where the user just selected) gives the scale factor.
fn physical_capture_box(region: ScreenRect) -> Result<PhysicalPixelBox, OcrError> {
    let area = logical_region_to_physical_box(region, scale_factor_under_cursor())
        .ok_or_else(|| capture_failure("capture region out of range"))?;
    Ok(clamp_box_to_max_dimension(area, ocr_max_image_dimension()))
}

/// Largest image side the OCR engine accepts (fallback when unreadable or 0).
fn ocr_max_image_dimension() -> u32 {
    OcrEngine::MaxImageDimension()
        .ok()
        .filter(|dimension| *dimension > 0)
        .unwrap_or(FALLBACK_MAX_OCR_DIMENSION)
}

/// Top-down opaque BGRA pixels of a screen area (layered windows included).
/// Guards are declared so they drop in the order GDI requires: deselect, delete, release.
fn capture_screen_bgra(area: PhysicalPixelBox) -> Result<Vec<u8>, OcrError> {
    let byte_len = bgra_byte_len(area.width, area.height).ok_or_else(|| capture_failure("capture too large"))?;
    let screen = ScreenDeviceContext::acquire()?;
    let memory = MemoryDeviceContext::compatible_with(&screen)?;
    let section = DibSection::create(&screen, area.width, area.height)?;
    let _selected = SelectedBitmap::select(&memory, &section)?;
    copy_screen_into_memory(&screen, &memory, area)?;
    let mut pixels = section.copy_pixels(byte_len);
    force_opaque_bgra(&mut pixels);
    Ok(pixels)
}

/// `BitBlt` from the screen into the memory DC, then flushes GDI before the bits are read.
fn copy_screen_into_memory(
    screen: &ScreenDeviceContext,
    memory: &MemoryDeviceContext,
    area: PhysicalPixelBox,
) -> Result<(), OcrError> {
    let operation = ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0);
    // SAFETY: both DCs are live; the destination bitmap is `area.width` x `area.height`.
    unsafe { BitBlt(memory.0, 0, 0, area.width, area.height, Some(screen.0), area.x, area.y, operation) }
        .map_err(winrt_failure)?;
    // SAFETY: no preconditions; required before touching DIB section bits directly.
    let _ = unsafe { GdiFlush() };
    Ok(())
}

/// Device context of the whole virtual screen, released on drop.
struct ScreenDeviceContext(HDC);

impl ScreenDeviceContext {
    /// `GetDC(NULL)`.
    fn acquire() -> Result<Self, OcrError> {
        // SAFETY: no preconditions; balanced by `ReleaseDC` in `Drop`.
        let context = unsafe { GetDC(None) };
        if context.is_invalid() { Err(capture_failure("GetDC failed")) } else { Ok(Self(context)) }
    }
}

impl Drop for ScreenDeviceContext {
    /// Releases the screen DC.
    fn drop(&mut self) {
        // SAFETY: paired with the successful `GetDC(None)`.
        unsafe { ReleaseDC(None, self.0) };
    }
}

/// Memory DC compatible with the screen, deleted on drop.
struct MemoryDeviceContext(HDC);

impl MemoryDeviceContext {
    /// `CreateCompatibleDC(screen)`.
    fn compatible_with(screen: &ScreenDeviceContext) -> Result<Self, OcrError> {
        // SAFETY: `screen` is a live DC; balanced by `DeleteDC` in `Drop`.
        let context = unsafe { CreateCompatibleDC(Some(screen.0)) };
        if context.is_invalid() { Err(capture_failure("CreateCompatibleDC failed")) } else { Ok(Self(context)) }
    }
}

impl Drop for MemoryDeviceContext {
    /// Deletes the memory DC.
    fn drop(&mut self) {
        // SAFETY: created by `CreateCompatibleDC`; deleted once.
        let _ = unsafe { DeleteDC(self.0) };
    }
}

/// Top-down 32-bit DIB section whose pixels we can read directly, deleted on drop.
struct DibSection {
    bitmap: HBITMAP,
    bits: *mut c_void,
}

impl DibSection {
    /// `CreateDIBSection` of `width` x `height` BGRA pixels.
    fn create(screen: &ScreenDeviceContext, width: i32, height: i32) -> Result<Self, OcrError> {
        let info = top_down_bgra_bitmap_info(width, height);
        let mut bits: *mut c_void = std::ptr::null_mut();
        // SAFETY: `info` and `bits` are valid for the call; no file mapping is used.
        let bitmap = unsafe { CreateDIBSection(Some(screen.0), &info, DIB_RGB_COLORS, &mut bits, None, 0) }
            .map_err(winrt_failure)?;
        // Built before the null check so `Drop` frees the bitmap on that path too.
        let section = Self { bitmap, bits };
        if section.bits.is_null() { Err(capture_failure("DIB section has no pixels")) } else { Ok(section) }
    }

    /// Copies the first `byte_len` bytes of pixels (must equal width x height x 4).
    fn copy_pixels(&self, byte_len: usize) -> Vec<u8> {
        // SAFETY: the section holds width x height x 4 bytes = `byte_len` (computed by the caller).
        unsafe { std::slice::from_raw_parts(self.bits as *const u8, byte_len) }.to_vec()
    }
}

impl Drop for DibSection {
    /// Deletes the bitmap (must already be deselected from any DC).
    fn drop(&mut self) {
        // SAFETY: created by `CreateDIBSection`; `SelectedBitmap` is dropped before us.
        let _ = unsafe { DeleteObject(HGDIOBJ::from(self.bitmap)) };
    }
}

/// `BITMAPINFO` for a top-down (negative height), uncompressed 32-bit image.
fn top_down_bgra_bitmap_info(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Keeps a bitmap selected into a memory DC; restores the previous object on drop.
struct SelectedBitmap<'a> {
    memory: &'a MemoryDeviceContext,
    previous: HGDIOBJ,
}

impl<'a> SelectedBitmap<'a> {
    /// `SelectObject(memory, bitmap)`.
    fn select(memory: &'a MemoryDeviceContext, section: &DibSection) -> Result<Self, OcrError> {
        // SAFETY: both handles are live; the previous object is restored in `Drop`.
        let previous = unsafe { SelectObject(memory.0, HGDIOBJ::from(section.bitmap)) };
        if previous.is_invalid() { Err(capture_failure("SelectObject failed")) } else { Ok(Self { memory, previous }) }
    }
}

impl Drop for SelectedBitmap<'_> {
    /// Puts the DC's original bitmap back so ours can be deleted.
    fn drop(&mut self) {
        // SAFETY: `previous` came from `SelectObject` on this same DC.
        unsafe { SelectObject(self.memory.0, self.previous) };
    }
}

/// `SoftwareBitmap` holding a copy of opaque BGRA pixels.
fn software_bitmap_from_bgra(pixels: &[u8], area: PhysicalPixelBox) -> ::windows::core::Result<SoftwareBitmap> {
    let bitmap = SoftwareBitmap::CreateWithAlpha(
        BitmapPixelFormat::Bgra8,
        area.width,
        area.height,
        BitmapAlphaMode::Premultiplied,
    )?;
    let writer = DataWriter::new()?;
    writer.WriteBytes(pixels)?;
    bitmap.CopyFromBuffer(&writer.DetachBuffer()?)?;
    Ok(bitmap)
}

/// Runs OCR and returns each recognized line's text, in the engine's reading order.
/// `join` blocks this worker; the caller's timeout abandons it when it is too slow.
fn recognize_bitmap_lines(engine: &OcrEngine, bitmap: &SoftwareBitmap) -> ::windows::core::Result<Vec<String>> {
    let result: OcrResult = engine.RecognizeAsync(bitmap)?.join()?;
    let mut texts = Vec::new();
    for line in &result.Lines()? {
        texts.push(line.Text()?.to_string_lossy());
    }
    Ok(texts)
}
