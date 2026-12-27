//! Pictures of a window, a part of it or a display, and turning them into PNG files with what Windows itself brings. A covered window
//! is pictured as it is, since Windows keeps what each window shows.
use super::{
    desktop::*,
    read, stage,
    uia::Record,
};
use base64::Engine;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::Path,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Gdi::*, Imaging::*},
        Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow},
        System::{Com::*, Com::StructuredStorage::*},
        UI::WindowsAndMessaging::PW_RENDERFULLCONTENT,
    },
    core::{HSTRING, Interface},
};

/// The longest side of a picture an agent gets. A model makes a larger one smaller itself.
const LONGEST: u32 = 1568;

/// Pixels in rows from the top, four bytes each: blue, green, red and one that says nothing
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// A bitmap in memory, let go of when it is no longer needed
struct Canvas {
    screen: HDC,
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    width: i32,
    height: i32,
}
impl Canvas {
    fn new(width: i32, height: i32) -> Outcome<Canvas> {
        if width < 1 || height < 1 || i64::from(width) * i64::from(height) > 200_000_000 {
            return Err(fail("NO_PICTURE", format!("The window is {width} by {height} pixels.")));
        }
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let before = SelectObject(dc, bitmap.into());
            let canvas = Canvas { screen, dc, bitmap, before, width, height };
            if bitmap.is_invalid() { Err(fail("NO_PICTURE", "Windows had no room for the picture.")) } else { Ok(canvas) }
        }
    }
    fn picture(&self) -> Outcome<Picture> {
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: self.width, biHeight: -self.height, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut pixels = vec![0u8; self.width as usize * self.height as usize * 4];
        let rows = unsafe {
            SelectObject(self.dc, self.before); // it can be read only while it is in no other hands
            let rows = GetDIBits(self.dc, self.bitmap, 0, self.height as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
            SelectObject(self.dc, self.bitmap.into());
            rows
        };
        if rows != self.height { Err(fail("NO_PICTURE", "Windows gave no picture.")) } else { Ok(Picture { width: self.width as u32, height: self.height as u32, pixels }) }
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
            ReleaseDC(None, self.screen);
        }
    }
}

impl Picture {
    /// The part of it at these pixels, as far as it has them
    fn part(&self, [left, top, width, height]: [i32; 4]) -> Outcome<Picture> {
        let edge = |at: i32, most: u32| at.clamp(0, most as i32) as usize;
        let (l, t) = (edge(left, self.width), edge(top, self.height));
        let (r, b) = (edge(left + width, self.width), edge(top + height, self.height));
        if r <= l || b <= t {
            return Err(fail("NOT_IN_VIEW", "That part is outside the window's picture."));
        }
        let mut pixels = Vec::with_capacity((r - l) * (b - t) * 4);
        for row in t..b {
            let from = row * self.width as usize * 4;
            pixels.extend_from_slice(&self.pixels[from + l * 4..from + r * 4]);
        }
        Ok(Picture { width: (r - l) as u32, height: (b - t) as u32, pixels })
    }
    /// Whether it is one color all over, as a window that never drew anything gives
    fn blank(&self) -> bool {
        let color = &self.pixels[..3];
        self.pixels.chunks_exact(4).all(|pixel| &pixel[..3] == color)
    }

    /// The bytes of a PNG file, made smaller first when the longest side is over a limit. Also how many of its pixels one of the PNG's
    /// stands for.
    pub fn png(&self, longest: Option<u32>) -> Outcome<(Vec<u8>, u32, u32)> {
        let most = longest.unwrap_or(u32::MAX);
        let side = self.width.max(self.height);
        let fit = |of: u32| if side > most { ((u64::from(of) * u64::from(most) + u64::from(side) / 2) / u64::from(side)).max(1) as u32 } else { of };
        let (width, height) = (fit(self.width), fit(self.height));
        unsafe {
            let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let source = factory.CreateBitmapFromMemory(self.width, self.height, &GUID_WICPixelFormat32bppBGR, self.width * 4, &self.pixels)?;
            let scaler = factory.CreateBitmapScaler()?;
            scaler.Initialize(&source, width, height, WICBitmapInterpolationModeFant)?;
            let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
            let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.ok_or_else(|| fail("NO_PICTURE", "Windows could not make a PNG."))?;
            frame.Initialize(None)?;
            frame.SetSize(width, height)?;
            let mut format = GUID_WICPixelFormat24bppBGR;
            frame.SetPixelFormat(&mut format)?;
            let plain = WICConvertBitmapSource(&format, &scaler.cast::<IWICBitmapSource>()?)?;
            frame.WriteSource(&plain, std::ptr::null())?;
            frame.Commit()?;
            encoder.Commit()?;
            let memory = GetHGlobalFromStream(&stream)?;
            let mut stat = STATSTG::default();
            stream.Stat(&mut stat, STATFLAG_NONAME)?;
            let at = windows::Win32::System::Memory::GlobalLock(memory);
            let bytes = std::slice::from_raw_parts(at.cast::<u8>(), stat.cbSize as usize).to_vec();
            let _ = windows::Win32::System::Memory::GlobalUnlock(memory);
            Ok((bytes, width, height))
        }
    }
    /// A picture file of any kind Windows can read
    pub fn from_file(path: &Path) -> Outcome<Picture> {
        unsafe {
            let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let decoder = factory.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).map_err(|error| fail("BAD_PATH", format!("'{}' is not a picture Windows can read ({}).", path.display(), error.message())))?;
            let frame = decoder.GetFrame(0)?;
            let plain = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGR, &frame.cast::<IWICBitmapSource>()?)?;
            let (mut width, mut height) = (0, 0);
            plain.GetSize(&mut width, &mut height)?;
            let mut pixels = vec![0u8; width as usize * height as usize * 4];
            plain.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
            Ok(Picture { width, height, pixels })
        }
    }
}

/// What a window shows, without the invisible border Windows adds around it
fn of_window(win: Win) -> Outcome<Picture> {
    if win.minimized() {
        return Err(fail("NOT_VISIBLE", "The window is minimized, and its app does not let it be pictured that way. Restore it with manage_window first."));
    }
    let [left, top, width, height] = win.rect();
    let seen = win.seen_rect();
    let whole = bounded("Taking the picture", at_most(8000, "No picture was taken.")?, move || {
        let canvas = Canvas::new(width, height)?;
        if !unsafe { PrintWindow(win.h(), canvas.dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)) }.as_bool() {
            return Err(fail("NO_PICTURE", "The window gave no picture."));
        }
        canvas.picture()
    })?;
    whole.part([seen[0] - left, seen[1] - top, seen[2], seen[3]])
}
/// A part of the screen as it is seen now
fn of_screen([left, top, width, height]: [i32; 4]) -> Outcome<Picture> {
    let canvas = Canvas::new(width, height)?;
    unsafe { BitBlt(canvas.dc, 0, 0, width, height, Some(canvas.screen), left, top, SRCCOPY | CAPTUREBLT) }?;
    canvas.picture()
}

// ---------- whether a picture changed ----------

/// How long a window is watched whose content only a picture shows. A phone's screen can take a second and a half.
const WATCH_MS: u64 = 2000;
/// More points than a blinking caret or a clock's second hand changes
const CHANGED: usize = 120;
/// The picture of each window before an action, and when it was taken. One for each is enough, since a window takes one action at a time.
static BEFORE: LazyLock<Mutex<HashMap<Win, (Instant, Picture)>>> = LazyLock::new(Mutex::default);
/// Longer than any action takes. What nobody asked for by then goes with the next one.
const KEPT: Duration = Duration::from_secs(40);

/// How many points differ clearly. Pictures of another size differ altogether.
fn differs(a: &Picture, b: &Picture) -> usize {
    if (a.width, a.height) != (b.width, b.height) {
        return usize::MAX;
    }
    a.pixels.chunks_exact(4).zip(b.pixels.chunks_exact(4)).filter(|(a, b)| (0..3).any(|n| a[n].abs_diff(b[n]) > 24)).count()
}
/// `picture.before`: keeps what a window shows now. Pages are left out, since they tell of their content themselves and draw late.
fn before(win: Win) -> Outcome {
    if win.minimized() || win.class().starts_with("Chrome_WidgetWin_") {
        return Ok(json!({ "kept": false }));
    }
    let picture = of_window(win)?;
    let mut all = lock(&BEFORE);
    all.retain(|_, (since, _)| since.elapsed() < KEPT);
    all.insert(win, (Instant::now(), picture));
    Ok(json!({ "kept": true }))
}
/// `picture.after`: whether the window shows something else since, watched until it has changed and rests, or the time is up. With `drop`
/// the picture is only let go of.
fn after(win: Win, p: &Value) -> Outcome {
    let Some((_, was)) = lock(&BEFORE).remove(&win).filter(|_| p["drop"] != true) else { return Ok(json!({})) };
    let end = Instant::now() + Duration::from_millis(WATCH_MS);
    let mut last = of_window(win)?;
    loop {
        let changed = differs(&was, &last) > CHANGED;
        if Instant::now() >= end {
            let now = of_window(win)?;
            return Ok(json!({ "changed": changed || differs(&was, &now) > CHANGED, "changing": differs(&last, &now) > CHANGED }));
        }
        pause(200);
        let now = of_window(win)?;
        let rests = differs(&last, &now) <= CHANGED;
        last = now;
        if changed && rests {
            return Ok(json!({ "changed": true, "changing": false }));
        }
    }
}

/// What the server gets: the picture for the agent, where on the screen it is from, and how much smaller it was made. With a path the
/// whole picture goes there too, at its own size.
fn answer(picture: &Picture, place: [i32; 4], p: &Value) -> Outcome {
    let (png, width, height) = picture.png(Some(LONGEST))?;
    let mut result = json!({ "place": place, "scale": f64::from(picture.width) / f64::from(width), "width": width, "height": height, "image": base64::engine::general_purpose::STANDARD.encode(&png) });
    if picture.blank() {
        result["blank"] = json!(true);
    }
    if let Some(path) = p["path"].as_str() {
        let whole = if picture.width == width { png } else { picture.png(None)?.0 };
        // What this program writes with administrator rights would belong to the administrators, and could replace what the user may
        // not. So the server writes it then.
        if only().is_some() {
            result["write"] = json!(base64::engine::general_purpose::STANDARD.encode(&whole));
        } else {
            save(Path::new(path), &whole)?;
        }
        result["path"] = json!(path);
        result["bytes"] = json!(whole.len());
        result["fullSize"] = json!([picture.width, picture.height]);
    }
    Ok(result)
}
pub fn save(path: &Path, bytes: &[u8]) -> Outcome<()> {
    let (owned, bytes) = (path.to_path_buf(), bytes.to_vec());
    let bad = |why: String| fail("BAD_PATH", format!("'{}' could not be written ({why}).", path.display()));
    if !path.is_absolute() {
        return Err(bad("give a full path".into()));
    }
    bounded("Writing the picture", at_most(10_000, "It was not written.")?, move || {
        if let Some(folder) = owned.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        Ok(std::fs::write(owned, bytes).map_err(|error| error.to_string()))
    })?
    .map_err(bad)
}

/// `picture.window`: a window, or the part of it a control takes up. `picture.screen`: a place on the screen
pub fn handle(op: &str, p: &Value) -> Outcome {
    if op == "picture.screen" {
        let side = |n: usize| p["place"][n].as_i64().unwrap_or(0) as i32;
        let place = [side(0), side(1), side(2), side(3)];
        return answer(&of_screen(place)?, place, p);
    }
    let win = Win(p["hwnd"].as_i64().unwrap_or(0) as isize);
    if !win.exists() {
        return Err(fail("WINDOW_GONE", ""));
    }
    match op {
        "picture.before" => return before(win),
        "picture.after" => return after(win, p),
        _ => {}
    }
    let take = || {
        // Where the part is, before the picture and after, since a window can scroll by itself
        let place = |record: &Record| read::resolve(win, record, read::until())?.rect().ok_or_else(|| fail("NOT_IN_VIEW", "That part has no place on the screen."));
        let target = p["target"].is_object().then(|| Record::from(&p["target"]));
        let part = target.as_ref().map(place).transpose()?;
        let mut picture = of_window(win)?;
        // Chromium can take a moment to draw after it has woken
        for _ in 0..6 {
            if !picture.blank() || time_left() < 1500 {
                break;
            }
            pause(150);
            picture = of_window(win)?;
        }
        let seen = win.seen_rect();
        let Some([left, top, right, bottom]) = part else { return answer(&picture, seen, p) };
        let place = [left.max(seen[0]), top.max(seen[1]), 0, 0];
        let place = [place[0], place[1], right.min(seen[0] + seen[2]) - place[0], bottom.min(seen[1] + seen[3]) - place[1]];
        answer(&picture.part([place[0] - seen[0], place[1] - seen[1], place[2], place[3]])?, place, p)
    };
    if stage::needs_unseen(win, false) { stage::unseen(win, take) } else { take() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caret_is_no_change_and_a_word_is() {
        let plain = |marked: usize| Picture { width: 100, height: 50, pixels: (0..5000).flat_map(|n| if n < marked { [255, 255, 255, 0] } else { [10, 10, 10, 0] }).collect() };
        assert_eq!(differs(&plain(0), &plain(0)), 0);
        assert!(differs(&plain(0), &plain(40)) <= CHANGED, "a caret");
        assert!(differs(&plain(0), &plain(400)) > CHANGED);
        assert!(differs(&plain(0), &Picture { width: 50, height: 100, ..plain(0) }) > CHANGED, "another size");
    }

    #[test]
    fn a_picture_keeps_its_pixels_through_a_png_and_a_part_is_the_right_one() {
        in_apartment(|| {
            let (width, height) = (40u32, 30u32);
            let pixels: Vec<u8> = (0..height).flat_map(|y| (0..width).flat_map(move |x| [x as u8 * 6, y as u8 * 8, 200, 0])).collect();
            let picture = Picture { width, height, pixels };
            assert!(!picture.blank());
            let part = picture.part([10, 5, 100, 4]).unwrap();
            assert_eq!((part.width, part.height, &part.pixels[..3]), (30, 4, &[60u8, 40, 200][..]));
            assert!(picture.part([50, 0, 5, 5]).is_err());
            let (png, w, h) = picture.png(None).unwrap();
            assert_eq!((w, h, &png[1..4]), (40, 30, &b"PNG"[..]));
            let file = std::env::temp_dir().join(format!("ecu-picture-{}.png", std::process::id()));
            std::fs::write(&file, png).unwrap();
            let back = Picture::from_file(&file).unwrap();
            std::fs::remove_file(file).unwrap();
            assert!(back.pixels.chunks(4).zip(picture.pixels.chunks(4)).all(|(a, b)| a[..3] == b[..3]));
            let (_, w, h) = picture.png(Some(20)).unwrap();
            assert_eq!((w, h), (20, 15));
        });
    }
}
