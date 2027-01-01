//! Typage: the text recognition that comes with Windows (`Windows.Media.Ocr`, public WinRT API). It
//! reads accents, on the computer itself, in the languages installed in Windows' settings.

use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

use crate::{Line, OcrError, OcrImage, RecognizeOptions, Recognizer, Word};

const ID: &str = "windows";

/// The Windows language tag that reads `code` (`"fr"` → `"fr-FR"`), if one is installed.
fn tag_of(code: &str) -> Option<String> {
    let installed = OcrEngine::AvailableRecognizerLanguages().ok()?;
    installed.into_iter().filter_map(|l| l.LanguageTag().ok()).map(|t| t.to_string()).find(|t| {
        let first = t.split('-').next().unwrap_or_default();
        first.eq_ignore_ascii_case(code)
    })
}

/// The languages offered when Windows has them installed.
const NAMES: &[(&str, &str)] =
    &[("en", "English"), ("fr", "French"), ("de", "German"), ("it", "Italian"), ("es", "Spanish"), ("pt", "Portuguese"), ("nl", "Dutch")];

fn failed(e: windows::core::Error) -> OcrError {
    OcrError::Recognize(e.message())
}

/// The recognition that comes with Windows.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsRecognizer;

impl Recognizer for WindowsRecognizer {
    fn id(&self) -> &'static str {
        ID
    }

    fn available(&self) -> bool {
        OcrEngine::AvailableRecognizerLanguages().and_then(|l| l.Size()).is_ok_and(|n| n > 0)
    }

    fn languages(&self) -> Vec<(String, String)> {
        NAMES.iter().filter(|(code, _)| tag_of(code).is_some()).map(|(code, name)| ((*code).to_string(), (*name).to_string())).collect()
    }

    fn recognize(&self, image: &OcrImage, options: &RecognizeOptions) -> Result<Vec<Line>, OcrError> {
        let tag = tag_of(&options.language)
            .ok_or_else(|| OcrError::Recognize(format!("Windows has no text recognition for the language {:?}", options.language)))?;
        let most = OcrEngine::MaxImageDimension().map_err(failed)?;
        let (width, height) = (image.width(), image.height());
        let (Ok(w), Ok(h)) = (i32::try_from(width), i32::try_from(height)) else { return Err(OcrError::ImageTooLarge) };
        if width.max(height) > most {
            return Err(OcrError::ImageTooLarge);
        }
        let read = || -> windows::core::Result<Vec<Line>> {
            let writer = DataWriter::new()?;
            writer.WriteBytes(image.rgba())?;
            let pixels = writer.DetachBuffer()?;
            let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&pixels, BitmapPixelFormat::Rgba8, w, h)?;
            // The recogniser takes this layout on every version of Windows.
            let bitmap = SoftwareBitmap::Convert(&bitmap, BitmapPixelFormat::Bgra8)?;
            let engine = OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&tag.as_str().into())?)?;
            let result = engine.RecognizeAsync(&bitmap)?.join()?;
            let mut lines = Vec::new();
            for line in result.Lines()? {
                let mut words = Vec::new();
                for word in line.Words()? {
                    let (text, r) = (word.Text()?.to_string(), word.BoundingRect()?);
                    if !text.trim().is_empty() {
                        words.push(Word::new(text, [r.X, r.Y, r.X + r.Width, r.Y + r.Height], ID));
                    }
                }
                if !words.is_empty() {
                    lines.push(Line { words });
                }
            }
            Ok(lines)
        };
        read().map_err(failed)
    }
}
