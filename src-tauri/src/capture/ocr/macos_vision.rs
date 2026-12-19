//! Lane A — macOS OCR backend: screenshot of a screen region (CoreGraphics) + Vision
//! `VNRecognizeTextRequest`. Vision is messaged dynamically through `objc2` (no Vision
//! binding crate is a dependency); every message signature follows Apple's headers.

use std::ffi::CStr;

use objc2::msg_send;
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
// Deprecated in favor of ScreenCaptureKit, which is async-only; still works for one grab.
#[allow(deprecated)]
use objc2_core_graphics::CGWindowListCreateImage;
use objc2_core_graphics::{CGImage, CGWindowImageOption, CGWindowListOption, kCGNullWindowID};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSString};

use super::{
    OcrError, RecognizedTextLine, ScreenTextRecognizer, ensure_capturable_region,
    ensure_screen_recording_permission, texts_in_reading_order,
};
use crate::domain::ScreenRect;

// Links Vision.framework so its classes are registered with the Objective-C runtime.
#[link(name = "Vision", kind = "framework")]
unsafe extern "C" {}

/// `VNRequestTextRecognitionLevelFast`: the accurate level rarely fits the 300 ms budget.
const RECOGNITION_LEVEL_FAST: isize = 1;
/// Languages Vision should expect, by priority (French is the design's fallback language).
const RECOGNITION_LANGUAGES: [&str; 2] = ["fr-FR", "en-US"];

/// `ScreenTextRecognizer` over CoreGraphics capture + Vision (stateless).
pub struct VisionTextRecognizer;

impl ScreenTextRecognizer for VisionTextRecognizer {
    /// Screenshots `region` (global logical coordinates) and returns its lines top to bottom.
    fn recognize_lines(&self, region: ScreenRect) -> Result<Vec<String>, OcrError> {
        ensure_screen_recording_permission()?;
        ensure_capturable_region(&region)?;
        // Worker threads have no autorelease pool: drain Vision's temporaries here.
        autoreleasepool(|_| {
            let image = capture_screen_region(region)?;
            let lines = recognize_text_lines(&image)?;
            Ok(texts_in_reading_order(lines))
        })
    }
}

/// Builds an OCR failure from a message.
fn recognition_failed(message: &str) -> OcrError {
    OcrError::RecognitionFailed(message.to_string())
}

/// Composited image of every on-screen window inside `region` (points, top-left origin).
fn capture_screen_region(region: ScreenRect) -> Result<CFRetained<CGImage>, OcrError> {
    let bounds = CGRect::new(CGPoint::new(region.x, region.y), CGSize::new(region.width, region.height));
    #[allow(deprecated)]
    let image = CGWindowListCreateImage(
        bounds,
        CGWindowListOption::OptionOnScreenOnly,
        kCGNullWindowID,
        CGWindowImageOption::BestResolution,
    );
    image.ok_or_else(|| recognition_failed("screen capture returned no image"))
}

/// Runs a text recognition request on `image` and returns the recognized lines.
fn recognize_text_lines(image: &CGImage) -> Result<Vec<RecognizedTextLine>, OcrError> {
    let request = new_text_recognition_request()?;
    let handler = new_image_request_handler(image)?;
    perform_request(&handler, &request)?;
    Ok(read_recognized_lines(&request))
}

/// Looks up a Vision class; `Unavailable` when Vision is missing (macOS < 10.15).
fn vision_class(name: &CStr) -> Result<&'static AnyClass, OcrError> {
    AnyClass::get(name).ok_or(OcrError::Unavailable)
}

/// A configured `VNRecognizeTextRequest` (fast level, language correction, fr/en).
fn new_text_recognition_request() -> Result<Retained<AnyObject>, OcrError> {
    let class = vision_class(c"VNRecognizeTextRequest")?;
    // SAFETY: `+new` on an NSObject subclass returns a retained instance or nil.
    let request: Option<Retained<AnyObject>> = unsafe { msg_send![class, new] };
    let request = request.ok_or_else(|| recognition_failed("VNRecognizeTextRequest init failed"))?;
    configure_text_recognition_request(&request);
    Ok(request)
}

/// Applies the recognition level, language correction and expected languages.
fn configure_text_recognition_request(request: &AnyObject) {
    let languages = recognition_languages();
    // SAFETY: setters declared on VNRecognizeTextRequest with exactly these argument types
    // (NSInteger, BOOL, NSArray<NSString *> *).
    unsafe {
        let _: () = msg_send![request, setRecognitionLevel: RECOGNITION_LEVEL_FAST];
        let _: () = msg_send![request, setUsesLanguageCorrection: true];
        let _: () = msg_send![request, setRecognitionLanguages: &*languages];
    }
}

/// `RECOGNITION_LANGUAGES` as an `NSArray<NSString>`.
fn recognition_languages() -> Retained<NSArray<NSString>> {
    let languages: Vec<Retained<NSString>> =
        RECOGNITION_LANGUAGES.iter().map(|language| NSString::from_str(language)).collect();
    NSArray::from_retained_slice(&languages)
}

/// A `VNImageRequestHandler` over `image`, with no options.
fn new_image_request_handler(image: &CGImage) -> Result<Retained<AnyObject>, OcrError> {
    let class = vision_class(c"VNImageRequestHandler")?;
    let options = NSDictionary::<NSString, AnyObject>::new();
    // SAFETY: `+alloc` then the initializer `initWithCGImage:options:` (CGImageRef, NSDictionary *).
    let handler: Option<Retained<AnyObject>> = unsafe {
        let allocated: Allocated<AnyObject> = msg_send![class, alloc];
        msg_send![allocated, initWithCGImage: image, options: &*options]
    };
    handler.ok_or_else(|| recognition_failed("VNImageRequestHandler init failed"))
}

/// Synchronously performs `request`; Vision's NSError becomes `RecognitionFailed`.
fn perform_request(handler: &AnyObject, request: &AnyObject) -> Result<(), OcrError> {
    let requests = NSArray::from_slice(&[request]);
    // SAFETY: `performRequests:error:` returns BOOL and fills an NSError on failure.
    let result: Result<(), Retained<NSError>> =
        unsafe { msg_send![handler, performRequests: &*requests, error: _] };
    result.map_err(|error| recognition_failed(&error.localizedDescription().to_string()))
}

/// Every observation of a performed request, as text lines with their boxes.
fn read_recognized_lines(request: &AnyObject) -> Vec<RecognizedTextLine> {
    // SAFETY: `results` is a nullable NSArray of VNRecognizedTextObservation.
    let observations: Option<Retained<NSArray<AnyObject>>> = unsafe { msg_send![request, results] };
    let observations = observations.map(|array| array.to_vec()).unwrap_or_default();
    observations.iter().filter_map(|observation| recognized_line(observation)).collect()
}

/// Best candidate text of one observation plus its normalized bounding box.
fn recognized_line(observation: &AnyObject) -> Option<RecognizedTextLine> {
    let text = best_candidate_text(observation)?;
    // SAFETY: `boundingBox` is a CGRect property of VNDetectedObjectObservation.
    let bounds: CGRect = unsafe { msg_send![observation, boundingBox] };
    Some(RecognizedTextLine {
        text,
        left: bounds.origin.x,
        bottom: bounds.origin.y,
        height: bounds.size.height,
    })
}

/// Text of the top-ranked `VNRecognizedText` candidate.
fn best_candidate_text(observation: &AnyObject) -> Option<String> {
    // SAFETY: `topCandidates:` takes an NSUInteger and returns NSArray<VNRecognizedText *>.
    let candidates: Option<Retained<NSArray<AnyObject>>> =
        unsafe { msg_send![observation, topCandidates: 1usize] };
    let best = candidates?.firstObject()?;
    // SAFETY: `string` is an NSString property of VNRecognizedText.
    let text: Option<Retained<NSString>> = unsafe { msg_send![&best, string] };
    text.map(|text| text.to_string())
}
