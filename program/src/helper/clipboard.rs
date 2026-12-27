//! The clipboard: text, files and pictures.
use super::{desktop::*, picture::{self, Picture}};
use crate::sys::wide;
use base64::Engine;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{DataExchange::*, Memory::*, Ole::*},
        UI::Shell::{DROPFILES, DragQueryFileW, HDROP},
    },
    core::w,
};

/// Held while the clipboard is open here. Another program can hold it for a moment.
struct Open;
impl Open {
    fn now() -> Outcome<Open> {
        let end = crate::common::now_ms() + 2000.min(time_left());
        loop {
            match unsafe { OpenClipboard(None) } {
                Ok(()) => return Ok(Open),
                Err(_) if crate::common::now_ms() < end => pause(25),
                Err(error) => return Err(fail("CLIPBOARD_BUSY", error.message())),
            }
        }
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

fn has(format: CLIPBOARD_FORMAT) -> bool {
    unsafe { IsClipboardFormatAvailable(u32::from(format.0)) }.is_ok()
}
/// The bytes of one format
fn bytes(format: u32) -> Option<Vec<u8>> {
    unsafe {
        let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
        let at = GlobalLock(memory);
        if at.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(at.cast::<u8>(), GlobalSize(memory)).to_vec();
        let _ = GlobalUnlock(memory);
        Some(bytes)
    }
}
fn put(format: u32, bytes: &[u8]) -> Outcome<()> {
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let at = GlobalLock(memory);
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.cast::<u8>(), bytes.len());
        let _ = GlobalUnlock(memory);
        // From here on it is Windows'
        SetClipboardData(format, Some(HANDLE(memory.0)))?;
    }
    Ok(())
}
fn png_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

pub fn handle(op: &str, p: &Value) -> Outcome {
    let p = p.clone();
    // The program that filled the clipboard may have to make the data now, and it can hang
    match op {
        "clipboard.read" => bounded("Reading the clipboard", at_most(8000, "It was not read.")?, move || read(&p)),
        "clipboard.set" => set(&p),
        "clipboard.clear" => {
            let _open = Open::now()?;
            acting("It was not cleared.")?;
            unsafe { EmptyClipboard() }?;
            Ok(json!({ "empty": unsafe { CountClipboardFormats() } == 0 }))
        }
        _ => Err(fail("INVALID_ARGUMENT", format!("Unknown op '{op}'"))),
    }
}

fn read(p: &Value) -> Outcome {
    let mut told = json!({});
    let mut found = None;
    {
        let _open = Open::now()?;
        if has(CF_HDROP)
            && let Ok(data) = unsafe { GetClipboardData(u32::from(CF_HDROP.0)) }
        {
            let drop = HDROP(data.0);
            let count = unsafe { DragQueryFileW(drop, u32::MAX, None) };
            let files: Vec<String> = (0..count)
                .map(|n| {
                    let mut name = vec![0u16; unsafe { DragQueryFileW(drop, n, None) } as usize + 1];
                    let length = unsafe { DragQueryFileW(drop, n, Some(&mut name)) } as usize;
                    String::from_utf16_lossy(&name[..length])
                })
                .collect();
            told["files"] = json!(files);
        }
        if has(CF_UNICODETEXT)
            && let Some(raw) = bytes(u32::from(CF_UNICODETEXT.0))
        {
            let units: Vec<u16> = raw.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|u| *u != 0).collect();
            told["text"] = json!(String::from_utf16_lossy(&units));
        }
        if has(CF_DIB) {
            found = bytes(u32::from(CF_DIB.0));
        }
    }
    if let Some(picture) = found.as_deref().and_then(from_dib) {
        let (png, width, height) = picture.png(Some(1568))?;
        told["picture"] = json!({ "width": picture.width, "height": picture.height });
        if let Some(path) = p["picture"].as_str() {
            let whole = if width == picture.width && height == picture.height { png } else { picture.png(None)?.0 };
            picture::save(Path::new(path), &whole)?;
            told["picture"]["path"] = json!(path);
        } else {
            told["image"] = json!(base64::engine::general_purpose::STANDARD.encode(&png));
        }
    }
    if told.as_object().is_some_and(serde_json::Map::is_empty) {
        told[if unsafe { CountClipboardFormats() } == 0 { "empty" } else { "other" }] = json!(true);
    }
    Ok(told)
}

/// The picture in a device independent bitmap, of the kinds programs put on the clipboard
fn from_dib(dib: &[u8]) -> Option<Picture> {
    let number = |at: usize| Some(i32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let (header, width, height) = (number(0)? as usize, number(4)?, number(8)?);
    let (depth, packing, colors) = (u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?), number(16)?, number(32)? as usize);
    if width < 1 || height == 0 || width > 30_000 || height.unsigned_abs() > 30_000 {
        return None;
    }
    // The colors of a small depth, or the three masks after the oldest header, come before the pixels
    let table = if depth <= 8 { 4 * if colors == 0 { 1usize << depth } else { colors } } else if header == 40 && packing == BI_BITFIELDS.0 as i32 { 12 } else { 0 };
    let (rows, wide) = (height.unsigned_abs() as usize, width as usize);
    let mut pixels = vec![0u8; wide * rows * 4];
    // Windows turns every kind into the plain one
    unsafe {
        let screen = GetDC(None);
        let out = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: width, biHeight: -(rows as i32), biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let bitmap = CreateDIBitmap(screen, Some(dib.as_ptr().cast()), CBM_INIT as u32, Some(dib.get(header + table..)?.as_ptr().cast()), Some(dib.as_ptr().cast()), DIB_RGB_COLORS);
        let mut out = out;
        let got = GetDIBits(screen, bitmap, 0, rows as u32, Some(pixels.as_mut_ptr().cast()), &mut out, DIB_RGB_COLORS);
        let _ = DeleteObject(bitmap.into());
        ReleaseDC(None, screen);
        (got == rows as i32).then_some(Picture { width: width as u32, height: rows as u32, pixels })
    }
}

fn set(p: &Value) -> Outcome {
    // Everything is ready before the clipboard is emptied
    let text = p["text"].as_str().map(|text| wide(text.replace("\r\n", "\n").replace('\n', "\r\n")).into_iter().flat_map(u16::to_le_bytes).collect::<Vec<u8>>());
    let files = p["files"].as_array().map(|files| {
        let mut list = Vec::new();
        for file in files.iter().filter_map(Value::as_str) {
            let owned = PathBuf::from(file);
            if !owned.is_absolute() || !bounded("Looking for the file", 3000, move || Ok(owned.exists()))? {
                return Err(fail("BAD_PATH", format!("There is no '{file}'. The clipboard is as it was.")));
            }
            list.extend(wide(file));
        }
        list.push(0);
        let head = DROPFILES { pFiles: size_of::<DROPFILES>() as u32, fWide: true.into(), ..Default::default() };
        let head = unsafe { std::slice::from_raw_parts((&raw const head).cast::<u8>(), size_of::<DROPFILES>()) };
        Ok([head.to_vec(), list.into_iter().flat_map(u16::to_le_bytes).collect()].concat())
    });
    let files = files.transpose()?;
    let picture = p["picture"].as_str().map(|path| Picture::from_file(Path::new(path)).map_err(|mut e| { e.message.push_str(" The clipboard is as it was."); e })).transpose()?;
    if text.is_none() && files.is_none() && picture.is_none() {
        return Err(fail("INVALID_ARGUMENT", "Give text, files or a picture. The clipboard is as it was."));
    }
    let picture = picture.map(|picture| {
        let head = BITMAPINFOHEADER { biSize: 40, biWidth: picture.width as i32, biHeight: picture.height as i32, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let head = unsafe { std::slice::from_raw_parts((&raw const head).cast::<u8>(), 40) };
        let row = picture.width as usize * 4;
        let dib: Vec<u8> = head.iter().copied().chain(picture.pixels.chunks(row).rev().flatten().copied()).collect();
        Ok::<_, Failure>((dib, picture.png(None)?.0))
    });
    let picture = picture.transpose()?;
    let _open = Open::now()?;
    acting("The clipboard is as it was.")?;
    unsafe { EmptyClipboard() }?;
    if let Some(text) = &text {
        put(u32::from(CF_UNICODETEXT.0), text)?;
    }
    if let Some(files) = &files {
        put(u32::from(CF_HDROP.0), files)?;
    }
    if let Some((dib, png)) = &picture {
        put(u32::from(CF_DIB.0), dib)?;
        put(png_format(), png)?;
    }
    Ok(json!({ "set": true }))
}
