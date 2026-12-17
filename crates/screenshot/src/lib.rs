//! User-initiated screenshots.
//!
//! The only way to request a screenshot is a [`ScreenshotRequest`], and its
//! only trigger is [`Trigger::UserAction`]. There is deliberately no timer,
//! schedule or event-driven trigger: automatic screenshots are forbidden by
//! `PRIVACY.md`, and the type system keeps it that way.
//!
//! [`capture`] takes the request, captures one monitor through
//! `dtm_platform::PlatformAdapter::capture_screen` and returns PNG bytes.
//! Storing the file and its database row is the runtime's job.

use dtm_core::error::{CoreError, CoreResult};
use dtm_platform::{PlatformAdapter, RawImage};
use serde::{Deserialize, Serialize};

/// Why a screenshot is being taken. Single variant by design.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// The user clicked "Capture" or pressed the capture shortcut.
    UserAction,
}

/// A screenshot request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenshotRequest {
    pub trigger: Trigger,
}

impl ScreenshotRequest {
    pub const fn from_user_action() -> Self {
        Self {
            trigger: Trigger::UserAction,
        }
    }
}

/// An encoded screenshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screenshot {
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
}

/// Encode RGBA pixels as PNG.
pub fn encode_png(image: &RawImage) -> CoreResult<Vec<u8>> {
    let expected = image.width as usize * image.height as usize * 4;
    if image.width == 0 || image.height == 0 || image.rgba.len() != expected {
        return Err(CoreError::Internal("invalid screenshot image".into()));
    }
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder
        .write_header()
        .map_err(|e| CoreError::Internal(format!("PNG encoding failed: {e}")))?;
    writer
        .write_image_data(&image.rgba)
        .map_err(|e| CoreError::Internal(format!("PNG encoding failed: {e}")))?;
    writer
        .finish()
        .map_err(|e| CoreError::Internal(format!("PNG encoding failed: {e}")))?;
    Ok(out)
}

/// Capture the monitor containing `point` for a user request.
pub fn capture(
    request: &ScreenshotRequest,
    adapter: &dyn PlatformAdapter,
    point: Option<(i32, i32)>,
) -> CoreResult<Screenshot> {
    let Trigger::UserAction = request.trigger;
    let image = adapter.capture_screen(point)?;
    Ok(Screenshot {
        width: image.width,
        height: image.height,
        png: encode_png(&image)?,
    })
}

#[cfg(test)]
mod tests {
    use dtm_core::ErrorCode;

    use super::*;

    #[test]
    fn only_user_action_trigger_exists() {
        let req = ScreenshotRequest::from_user_action();
        assert_eq!(
            serde_json::to_string(&req.trigger).unwrap(),
            "\"user_action\""
        );
    }

    #[test]
    fn encodes_valid_png_and_rejects_bad_buffers() {
        let image = RawImage {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
        };
        let png = encode_png(&image).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let reader = decoder.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (2, 1));

        let bad = RawImage {
            width: 2,
            height: 2,
            rgba: vec![0; 4],
        };
        assert_eq!(encode_png(&bad).unwrap_err().code(), ErrorCode::Internal);
    }
}
