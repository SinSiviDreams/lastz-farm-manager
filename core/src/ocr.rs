//! Reads the text on a screenshot with the text recognition built into Windows.

use anyhow::{Context, Result};
use serde::Serialize;

/// A line of text and where it is on the screenshot, in the emulator's pixels.
#[derive(Debug, Clone, Serialize)]
pub struct Line {
    pub text: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// Each word with its x and width: things that stand side by side are often taken for one line.
    pub words: Vec<(String, i32, i32)>,
}

impl Line {
    pub fn centre(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
}

/// Which lettering to look for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ink {
    Any,
    /// Only white letters, as on buttons and titles, whose coloured backgrounds confuse the normal reading.
    White,
}

pub fn read(png: &[u8]) -> Result<Vec<Line>> {
    read_ink(png, Ink::Any)
}

#[cfg(windows)]
pub fn read_ink(png: &[u8], ink: Ink) -> Result<Vec<Line>> {
    read_part(png, ink, None)
}

/// Only a part (x, y, width, height), which finds small print that is lost among everything else.
#[cfg(windows)]
pub fn read_part(png: &[u8], ink: Ink, part: Option<(i32, i32, i32, i32)>) -> Result<Vec<Line>> {
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapBounds, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
        ExifOrientationMode,
    };
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

    /// The game's small print is only about 12 pixels high; recognition is much better on an enlarged picture.
    const SCALE: u32 = 3;

    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(png)?;
    writer.StoreAsync()?.get()?;
    writer.FlushAsync()?.get()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.get()?;
    let transform = BitmapTransform::new()?;
    transform.SetScaledWidth(decoder.PixelWidth()? * SCALE)?;
    transform.SetScaledHeight(decoder.PixelHeight()? * SCALE)?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Cubic)?;
    let (left, top) = part.map_or((0, 0), |p| (p.0, p.1));
    if let Some((x, y, w, h)) = part {
        let [x, y, w, h] = [x, y, w, h].map(|v| v.max(0) as u32 * SCALE);
        transform.SetBounds(BitmapBounds { X: x, Y: y, Width: w, Height: h })?;
    }
    let bitmap = decoder
        .GetSoftwareBitmapTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Premultiplied,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .get()?;
    let bitmap = match ink {
        Ink::Any => bitmap,
        Ink::White => keep_white(&bitmap)?,
    };
    let engine = OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&"en-US".into())?)
        .or_else(|_| OcrEngine::TryCreateFromUserProfileLanguages())
        .context("Windows has no text recognition for English installed")?;
    let mut out = Vec::new();
    for line in engine.RecognizeAsync(&bitmap)?.get()?.Lines()? {
        let (mut x1, mut y1, mut x2, mut y2) = (f32::MAX, f32::MAX, 0f32, 0f32);
        let s = |v: f32| (v / SCALE as f32).round() as i32;
        let mut words = Vec::new();
        for word in line.Words()? {
            let r = word.BoundingRect()?;
            (x1, y1) = (x1.min(r.X), y1.min(r.Y));
            (x2, y2) = (x2.max(r.X + r.Width), y2.max(r.Y + r.Height));
            words.push((word.Text()?.to_string(), left + s(r.X), s(r.Width)));
        }
        out.push(Line { text: line.Text()?.to_string(), x: left + s(x1), y: top + s(y1), w: s(x2 - x1), h: s(y2 - y1), words });
    }
    Ok(out)
}

/// Black where the picture is nearly white, white everywhere else.
#[cfg(windows)]
fn keep_white(bitmap: &windows::Graphics::Imaging::SoftwareBitmap) -> Result<windows::Graphics::Imaging::SoftwareBitmap> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Storage::Streams::{Buffer, DataReader, DataWriter};
    let (w, h) = (bitmap.PixelWidth()?, bitmap.PixelHeight()?);
    let size = (w * h * 4) as u32;
    let buffer = Buffer::Create(size)?;
    bitmap.CopyToBuffer(&buffer)?;
    let mut px = vec![0u8; size as usize];
    DataReader::FromBuffer(&buffer)?.ReadBytes(&mut px)?;
    let grey: Vec<u8> = px.chunks_exact(4).map(|p| if p[..3].iter().all(|&c| c > 185) { 0 } else { 255 }).collect();
    let writer = DataWriter::new()?;
    writer.WriteBytes(&grey)?;
    Ok(SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Gray8, w, h)?)
}

#[cfg(not(windows))]
pub fn read_ink(_: &[u8], _: Ink) -> Result<Vec<Line>> {
    anyhow::bail!("text recognition needs Windows")
}

#[cfg(not(windows))]
pub fn read_part(_: &[u8], _: Ink, _: Option<(i32, i32, i32, i32)>) -> Result<Vec<Line>> {
    anyhow::bail!("text recognition needs Windows")
}
