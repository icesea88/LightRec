#![allow(unused_must_use)]
use crate::{
    audio::{session_pids, Source},
    logic::*,
    record::{self, Config, Event},
    video::Target,
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
        Arc,
    },
    time::Instant,
};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{
            Com::*, Diagnostics::ToolHelp::*, LibraryLoader::*, SystemInformation::*, Threading::*,
        },
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
};
mod folder;
mod paint;
mod tray;
unsafe fn memory(peak: bool) -> String {
    use windows::Win32::System::ProcessStatus::*;
    let mut m = PROCESS_MEMORY_COUNTERS::default();
    if GetProcessMemoryInfo(
        GetCurrentProcess(),
        &mut m,
        std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as _,
    )
    .is_err()
    {
        return String::new();
    }
    let bytes = if peak {
        m.PeakWorkingSetSize
    } else {
        m.WorkingSetSize
    };
    format!("{} MiB", bytes.div_ceil(1048576))
}
const WIDTH: i32 = 536;
const HEIGHT: i32 = 644;
const ROWS: usize = 9;
const MAIN: PCWSTR = w!("LightRec.Main");
const OVER: PCWSTR = w!("LightRec.Area");
const EXIT: u32 = WM_APP + 3;
#[derive(Clone)]
struct Screen {
    handle: isize,
    rect: RECT,
    label: String,
}
#[derive(Clone)]
struct Window {
    id: isize,
    pid: u32,
    label: String,
}
#[derive(Clone)]
struct AppRow {
    pid: u32,
    name: String,
    birth: u64,
    active: bool,
}
#[derive(Default, Clone, Copy, PartialEq)]
enum Page {
    #[default]
    Home,
    Screens,
    Windows,
    Apps,
    Rate,
    Key,
}
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Full,
    Area,
    Window,
}
#[derive(Clone, Copy, PartialEq)]
enum Sound {
    All,
    Only,
    None,
}
struct Running {
    stop: Arc<AtomicBool>,
    rx: Receiver<Event>,
    start: Option<Instant>,
    closing: bool,
    path: PathBuf,
}
struct Ui {
    tray: tray::Tray,
    hwnd: HWND,
    dpi: u32,
    mode: Mode,
    sound: Sound,
    screen: Screen,
    area: Option<(i32, i32, u32, u32)>,
    window: Option<Window>,
    page: Page,
    scroll: usize,
    monitors: Vec<Screen>,
    windows: Vec<Window>,
    apps: Vec<AppRow>,
    chosen: BTreeMap<u32, AppRow>,
    draft: BTreeSet<u32>,
    mic: bool,
    level: usize,
    fps: u32,
    typed: String,
    key: (u32, u32),
    bound: bool,
    folder: PathBuf,
    note: String,
    run: Option<Running>,
    hover: (i32, i32),
    overlay: HWND,
    drag: Option<(i32, i32)>,
    end: (i32, i32),
}
thread_local! {static STATE:RefCell<Option<Ui>>=const{RefCell::new(None)};}
unsafe fn monitors() -> Vec<Screen> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, rc: *mut RECT, l: LPARAM) -> BOOL {
        let list = &mut *(l.0 as *mut Vec<Screen>);
        let r = *rc;
        let label = format!(
            "显示器 {}   ·   {} × {}{}",
            list.len() + 1,
            r.right - r.left,
            r.bottom - r.top,
            if r.left == 0 && r.top == 0 {
                "   ·   主屏"
            } else {
                ""
            }
        );
        list.push(Screen {
            handle: m.0 as _,
            rect: r,
            label,
        });
        TRUE
    }
    let mut list: Vec<Screen> = vec![];
    EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut list as *mut _ as _));
    list.sort_by_key(|s| s.rect.left != 0 || s.rect.top != 0);
    list
}
unsafe fn all_windows() -> Vec<Window> {
    unsafe extern "system" fn add(h: HWND, l: LPARAM) -> BOOL {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == 0
            || pid == std::process::id()
            || !IsWindowVisible(h).as_bool()
            || h == GetShellWindow()
        {
            return TRUE;
        }
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
        if cloaked != 0 {
            return TRUE;
        }
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(h, &mut buf);
        if len > 0 {
            let name = String::from_utf16_lossy(&buf[..len as usize]);
            let label = if IsIconic(h).as_bool() {
                format!("[已最小化]  {name}")
            } else {
                name
            };
            (*(l.0 as *mut Vec<Window>)).push(Window {
                id: h.0 as _,
                pid,
                label,
            });
        }
        TRUE
    }
    let mut list = vec![];
    EnumWindows(Some(add), LPARAM(&mut list as *mut _ as _));
    list
}
unsafe fn birth(pid: u32) -> Option<u64> {
    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let [mut a, mut b, mut c, mut d] = [FILETIME::default(); 4];
    let ok = GetProcessTimes(h, &mut a, &mut b, &mut c, &mut d);
    CloseHandle(h);
    ok.ok()?;
    Some((a.dwHighDateTime as u64) << 32 | a.dwLowDateTime as u64)
}
unsafe fn processes() -> Result<(BTreeMap<u32, u32>, BTreeMap<u32, String>)> {
    let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
    let mut e = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as _,
        ..Default::default()
    };
    let (mut parents, mut names) = (BTreeMap::new(), BTreeMap::new());
    let mut ok = Process32FirstW(snapshot, &mut e);
    while ok.is_ok() {
        let n = e
            .szExeFile
            .iter()
            .position(|&x| x == 0)
            .unwrap_or(e.szExeFile.len());
        names.insert(e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..n]));
        parents.insert(e.th32ProcessID, e.th32ParentProcessID);
        ok = Process32NextW(snapshot, &mut e);
    }
    CloseHandle(snapshot);
    Ok((parents, names))
}
unsafe fn known(id: &GUID) -> PathBuf {
    if let Ok(p) = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) {
        let path = PathBuf::from(p.to_string().unwrap_or_default());
        CoTaskMemFree(Some(p.0.cast()));
        return path;
    }
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default())
}
unsafe fn prefs() -> PathBuf {
    known(&FOLDERID_LocalAppData)
        .join("LightRec")
        .join("settings.txt")
}
unsafe fn key_label((m, k): (u32, u32)) -> String {
    let mut s = String::new();
    for (mask, name) in [
        (2, "Ctrl + "),
        (1, "Alt + "),
        (4, "Shift + "),
        (8, "Win + "),
    ] {
        if m & mask != 0 {
            s.push_str(name)
        }
    }
    let mut buf = [0; 64];
    let n = GetKeyNameTextW((MapVirtualKeyW(k, MAPVK_VK_TO_VSC) << 16) as _, &mut buf);
    if n > 0 {
        s.push_str(&String::from_utf16_lossy(&buf[..n as usize]))
    } else {
        s.push_str(&format!("VK {k}"))
    }
    s
}
fn window_style() -> WINDOW_STYLE {
    WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX
}
unsafe fn layout(m: HMONITOR, physical: u32) -> Result<(RECT, u32, i32, i32)> {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as _,
        ..Default::default()
    };
    GetMonitorInfoW(m, &mut info).ok()?;
    let work = info.rcWork;
    let mut frame = RECT::default();
    AdjustWindowRectExForDpi(
        &mut frame,
        window_style(),
        false,
        WINDOW_EX_STYLE(0),
        physical,
    )?;
    let fw = frame.right - frame.left;
    let fh = frame.bottom - frame.top;
    let max_dpi = ((work.bottom - work.top - fh - 8) * 96 / HEIGHT)
        .min((work.right - work.left - fw - 8) * 96 / WIDTH);
    let dpi = physical.min(max_dpi.max(48) as u32);
    Ok((work, dpi, scale(WIDTH, dpi) + fw, scale(HEIGHT, dpi) + fh))
}
fn scale(v: i32, dpi: u32) -> i32 {
    (v * dpi as i32 + 48) / 96
}
fn pt(l: LPARAM) -> (i32, i32) {
    (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32)
}
fn area_rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
unsafe fn message(hwnd: HWND, s: &str) {
    MessageBoxW(
        hwnd,
        &HSTRING::from(s),
        w!("轻录  ·  LightRec"),
        MB_OK | MB_ICONINFORMATION,
    );
}
impl Ui {
    unsafe fn init(hwnd: HWND, screen: Screen, dpi: u32, tray: tray::Tray) -> Self {
        let settings = std::fs::read_to_string(prefs()).unwrap_or_default();
        let (v, folder) = read_settings(&settings);
        let folder = folder
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| known(&FOLDERID_Videos).join("LightRec"));
        let key = (
            v.get(2).copied().unwrap_or(0) & 15,
            v.get(3).copied().unwrap_or(120).clamp(1, 254),
        );
        let bound = RegisterHotKey(hwnd, 1, MOD_NOREPEAT | HOT_KEY_MODIFIERS(key.0), key.1).is_ok();
        Self {
            hwnd,
            dpi,
            mode: Mode::Full,
            sound: Sound::None,
            screen,
            area: None,
            window: None,
            page: Page::Home,
            scroll: 0,
            monitors: vec![],
            windows: vec![],
            apps: vec![],
            chosen: BTreeMap::new(),
            draft: BTreeSet::new(),
            mic: false,
            level: v.get(1).copied().unwrap_or(1).min(2) as usize,
            fps: v.first().copied().unwrap_or(60).clamp(1, 120),
            typed: String::new(),
            key,
            bound,
            folder,
            tray,
            note: if bound {
                String::new()
            } else {
                "快捷键冲突，请点击按键重新设置".into()
            },
            run: None,
            hover: (-1, -1),
            overlay: HWND::default(),
            drag: None,
            end: (0, 0),
        }
    }
    fn count(&self) -> usize {
        match self.page {
            Page::Screens => self.monitors.len(),
            Page::Windows => self.windows.len(),
            Page::Apps => self.apps.len(),
            _ => 0,
        }
    }
    unsafe fn list(&mut self, page: Page) {
        self.scroll = 0;
        match page {
            Page::Screens => self.monitors = monitors(),
            Page::Windows => self.windows = all_windows(),
            Page::Apps => {
                let Ok((parents, names)) = processes() else {
                    message(self.hwnd, "无法读取进程列表");
                    return;
                };
                let mut visible: BTreeSet<_> = all_windows().iter().map(|w| w.pid).collect();
                let mut sound = BTreeSet::new();
                for mut pid in session_pids().unwrap_or_default() {
                    // Browser audio is often owned by a utility subprocess.
                    for _ in 0..32 {
                        let Some(&p) = parents.get(&pid) else { break };
                        if visible.contains(&pid) || names.get(&p) != names.get(&pid) || p == pid {
                            break;
                        }
                        pid = p;
                    }
                    sound.insert(pid);
                    visible.insert(pid);
                }
                visible.extend(self.chosen.keys().copied());
                self.apps = visible
                    .into_iter()
                    .filter_map(|pid| {
                        Some(AppRow {
                            pid,
                            name: names.get(&pid)?.clone(),
                            birth: birth(pid)?,
                            active: sound.contains(&pid),
                        })
                    })
                    .collect();
                self.apps
                    .sort_by_key(|r| (!r.active, r.name.to_lowercase(), r.pid));
                self.draft = self
                    .apps
                    .iter()
                    .filter(|a| self.chosen.get(&a.pid).is_some_and(|v| v.birth == a.birth))
                    .map(|a| a.pid)
                    .collect();
            }
            _ => (),
        }
        self.page = page;
    }
    unsafe fn begin_area(&mut self) {
        let r = self.screen.rect;
        self.drag = None;
        self.page = Page::Home;
        let Ok(h) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            OVER,
            w!("框选录制范围"),
            WS_POPUP,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            None,
            None,
            GetModuleHandleW(None).unwrap_or_default(),
            None,
        ) else {
            message(self.hwnd, "无法显示框选工具");
            return;
        };
        self.overlay = h;
        SetLayeredWindowAttributes(h, COLORREF(0xff00ff), 152, LWA_ALPHA | LWA_COLORKEY);
        ShowWindow(self.hwnd, SW_HIDE);
        ShowWindow(h, SW_SHOW);
        SetForegroundWindow(h);
        SetWindowPos(
            h,
            HWND_TOPMOST,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_SHOWWINDOW,
        );
        InvalidateRect(h, None, false);
    }
    unsafe fn end_area(&mut self, accept: bool) {
        let h = std::mem::take(&mut self.overlay);
        if h.is_invalid() {
            return;
        }
        ReleaseCapture();
        DestroyWindow(h);
        ShowWindow(self.hwnd, SW_SHOW);
        SetForegroundWindow(self.hwnd);
        if let (true, Some(a)) = (accept, self.drag.take()) {
            let rect = even_rect(a, self.end);
            if rect.2 >= 64 && rect.3 >= 64 {
                self.area = Some(rect);
                self.mode = Mode::Area;
            } else {
                message(self.hwnd, "请至少框选 64 × 64 像素。");
            }
        }
        InvalidateRect(self.hwnd, None, false);
    }
    unsafe fn toggle(&mut self) {
        if let Some(r) = &self.run {
            r.stop.store(true, Ordering::Relaxed);
            return;
        }
        if self.page != Page::Home || !self.overlay.is_invalid() {
            return;
        }
        let target = match self.mode {
            Mode::Full => Target::Screen(self.screen.handle, None),
            Mode::Area => {
                if self.area.is_none() {
                    self.begin_area();
                    return;
                }
                Target::Screen(self.screen.handle, self.area)
            }
            Mode::Window => {
                let Some(w) = &self.window else {
                    self.list(Page::Windows);
                    return;
                };
                Target::Window(w.id, w.pid)
            }
        };
        if self.mode != Mode::Window
            && !monitors()
                .iter()
                .any(|s| s.handle == self.screen.handle && s.rect == self.screen.rect)
        {
            message(self.hwnd, "显示设置已变化，请重新选择显示器。");
            self.list(Page::Screens);
            return;
        }
        let mut sources = vec![];
        match self.sound {
            Sound::All => sources.push(Source::System),
            Sound::Only => {
                if self.chosen.is_empty()
                    || self.chosen.values().any(|a| birth(a.pid) != Some(a.birth))
                {
                    message(
                        self.hwnd,
                        "部分应用已经退出或重启，请重新选择要录制的应用。",
                    );
                    self.list(Page::Apps);
                    return;
                }
                let Ok((parents, _)) = processes() else {
                    message(self.hwnd, "无法读取进程关系。");
                    return;
                };
                for id in roots(&self.chosen.keys().copied().collect(), &parents) {
                    sources.push(Source::App(id))
                }
            }
            _ => (),
        }
        if self.mic {
            sources.push(Source::Mic)
        }
        if let Err(e) = std::fs::create_dir_all(&self.folder) {
            message(self.hwnd, &e.to_string());
            return;
        }
        let t = GetLocalTime();
        let path = self.folder.join(format!(
            "LightRec_{:04}{:02}{:02}_{:02}{:02}{:02}_{:03}.mp4",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
        ));
        if path.exists() {
            message(self.hwnd, "文件已存在，请重试");
            return;
        }
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.note.clear();
        self.run = Some(Running {
            stop: stop.clone(),
            rx,
            start: None,
            closing: false,
            path: path.clone(),
        });
        SetTimer(self.hwnd, 1, 180, None);
        SetWindowTextW(self.hwnd, w!("准备录制  ·  轻录"));
        if self.bound && self.mode != Mode::Window && !self.hide_to_tray(false) {
            ShowWindow(self.hwnd, SW_MINIMIZE);
        }
        record::spawn(
            Config {
                target,
                fps: self.fps,
                level: self.level,
                sources,
                path,
            },
            stop,
            tx,
        );
    }
    unsafe fn tick(&mut self) {
        let Some(r) = &mut self.run else { return };
        while let Ok(event) = r.rx.try_recv() {
            match event {
                Event::Started(at) => r.start = Some(at),
                Event::Finished(result) => {
                    KillTimer(self.hwnd, 1);
                    SetWindowTextW(self.hwnd, w!("轻录  ·  LightRec"));
                    let r = self.run.take().unwrap();
                    self.refresh_tray(false);
                    if result.is_err() || (!self.tray.manual && !r.closing) {
                        self.restore();
                    }
                    if let Err(e) = result {
                        self.note = "录制中断，请检查输出目录".into();
                        message(
                            self.hwnd,
                            &format!("{e}\n\n如已开始写入，可在“打开目录”中检查文件。"),
                        );
                    } else if r.start.is_some() && r.path.metadata().is_ok_and(|f| f.len() > 0) {
                        self.note = format!(
                            "已保存   {}   ·   进程峰值 {}",
                            r.path.file_name().unwrap_or_default().to_string_lossy(),
                            memory(true)
                        );
                    } else {
                        self.note = "录制已取消".into()
                    }
                    if r.closing {
                        PostQuitMessage(0)
                    }
                    break;
                }
            }
        }
    }
    unsafe fn click(&mut self, x: i32, y: i32) {
        let hit = |a: i32, b: i32, w: i32, h: i32| x >= a && x < a + w && y >= b && y < b + h;
        let done = hit(363, 568, 149, 50);
        if self.page != Page::Home {
            if hit(24, 568, 116, 50) {
                self.page = Page::Home;
                return;
            }
            match self.page {
                Page::Key => return,
                Page::Rate => {
                    for (i, n) in [15, 24, 30, 48, 60, 120].into_iter().enumerate() {
                        if hit(48 + i as i32 % 3 * 150, 260 + i as i32 / 3 * 64, 138, 52) {
                            self.typed = n.to_string();
                        }
                    }
                    if done {
                        self.confirm_rate();
                    }
                }
                _ => {
                    if hit(155, 568, 90, 50) {
                        self.scroll = self.scroll.saturating_sub(ROWS);
                    }
                    if hit(251, 568, 90, 50) {
                        self.scroll = (self.scroll + ROWS).min(self.count().saturating_sub(ROWS));
                    }
                    if hit(24, 99, 488, 45 * ROWS as i32) {
                        let i = self.scroll + ((y - 99) / 45) as usize;
                        if i >= self.count() {
                            return;
                        }
                        match self.page {
                            Page::Screens => {
                                self.screen = self.monitors[i].clone();
                                self.area = None;
                                self.mode = Mode::Full;
                                self.page = Page::Home;
                            }
                            Page::Windows => {
                                self.window = Some(self.windows[i].clone());
                                self.mode = Mode::Window;
                                self.page = Page::Home;
                            }
                            Page::Apps => {
                                let pid = self.apps[i].pid;
                                if !self.draft.remove(&pid) {
                                    self.draft.insert(pid);
                                }
                            }
                            _ => (),
                        }
                    }
                    if done {
                        if self.page == Page::Apps {
                            self.chosen = self
                                .apps
                                .iter()
                                .filter(|a| self.draft.contains(&a.pid))
                                .map(|a| (a.pid, a.clone()))
                                .collect();
                            self.sound = if self.chosen.is_empty() {
                                Sound::None
                            } else {
                                Sound::Only
                            };
                            self.page = Page::Home;
                        } else {
                            self.list(self.page)
                        }
                    }
                }
            }
            return;
        }
        if hit(24, 550, 488, 52) {
            self.toggle();
            return;
        }
        if hit(405, 462, 107, 40) {
            if !self.hide_to_tray(true) {
                ShowWindow(self.hwnd, SW_MINIMIZE);
            }
            return;
        }
        if hit(405, 502, 107, 40) {
            self.open_folder();
            return;
        }
        if self.run.is_some() {
            return;
        }
        if hit(24, 502, 381, 40) {
            self.select_folder();
            return;
        }
        self.note.clear();
        for i in 0..3 {
            if hit(40 + i * 154, 98, 148, 62) {
                match i {
                    0 => self.mode = Mode::Full,
                    1 => self.begin_area(),
                    _ => self.list(Page::Windows),
                }
                return;
            }
            if hit(156 + i * 116, 292, 108, 36) {
                self.level = i as usize;
                self.save();
                return;
            }
            if hit(156 + i * 116, 366, 108, 36) {
                match i {
                    0 => self.sound = Sound::All,
                    1 => self.list(Page::Apps),
                    _ => self.sound = Sound::None,
                }
                return;
            }
        }
        if hit(34, 168, 468, 46) {
            match self.mode {
                Mode::Window => self.list(Page::Windows),
                Mode::Area => self.begin_area(),
                Mode::Full => self.list(Page::Screens),
            }
        } else if hit(156, 246, 108, 36) {
            self.fps = 30;
            self.save()
        } else if hit(272, 246, 108, 36) {
            self.fps = 60;
            self.save()
        } else if hit(388, 246, 108, 36) {
            self.page = Page::Rate;
            self.typed.clear()
        } else if hit(36, 408, 464, 43) {
            self.mic = !self.mic
        } else if hit(24, 462, 370, 40) {
            self.page = Page::Key;
        }
    }
    unsafe fn confirm_rate(&mut self) {
        if self.typed.is_empty() {
            self.page = Page::Home;
            return;
        }
        match self.typed.parse::<u32>() {
            Ok(n @ 1..=120) => {
                self.fps = n;
                self.page = Page::Home;
                self.save();
            }
            _ => message(self.hwnd, "请输入 1 到 120 之间的整数。"),
        }
    }
    unsafe fn keydown(&mut self, k: u32) {
        if k == 27 {
            self.page = Page::Home;
            return;
        }
        match self.page {
            Page::Key => {
                if matches!(k,16..=18|91|92|160..=165) {
                    return;
                }
                let mut mods = 0;
                for (mask, vk) in [(1, 18), (2, 17), (4, 16), (8, 91), (8, 92)] {
                    if GetKeyState(vk) < 0 {
                        mods |= mask
                    }
                }
                if mods == 0 && !(112..=135).contains(&k) {
                    message(
                        self.hwnd,
                        "请使用功能键，或配合 Ctrl、Alt、Shift、Win 设置组合键。",
                    );
                    return;
                }
                if self.bound {
                    UnregisterHotKey(self.hwnd, 1);
                }
                if RegisterHotKey(self.hwnd, 1, MOD_NOREPEAT | HOT_KEY_MODIFIERS(mods), k).is_ok() {
                    self.bound = true;
                    self.key = (mods, k);
                    self.page = Page::Home;
                    self.save();
                } else {
                    self.bound = RegisterHotKey(
                        self.hwnd,
                        1,
                        MOD_NOREPEAT | HOT_KEY_MODIFIERS(self.key.0),
                        self.key.1,
                    )
                    .is_ok();
                    message(self.hwnd, "该快捷键已被占用，请换一个组合。")
                }
            }
            Page::Rate => match k {
                8 => {
                    self.typed.pop();
                }
                13 => self.confirm_rate(),
                48..=57 | 96..=105 => {
                    if self.typed.len() >= 3 {
                        self.typed.clear()
                    }
                    self.typed.push(char::from(
                        b'0' + if k < 60 { k as u8 - 48 } else { k as u8 - 96 },
                    ));
                }
                _ => (),
            },
            _ => (),
        }
    }
    unsafe fn handle(&mut self, h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> bool {
        if h == self.overlay {
            let (x, y) = pt(l);
            let r = self.screen.rect;
            let p = (x.clamp(0, r.right - r.left), y.clamp(0, r.bottom - r.top));
            match msg {
                WM_LBUTTONDOWN => {
                    self.drag = Some(p);
                    self.end = p;
                    SetCapture(h);
                }
                WM_MOUSEMOVE if self.drag.is_some() => {
                    self.end = p;
                }
                WM_LBUTTONUP if self.drag.is_some() => {
                    self.end = p;
                    self.end_area(true);
                    return true;
                }
                WM_RBUTTONDOWN | WM_CLOSE => {
                    self.end_area(false);
                    return true;
                }
                WM_KEYDOWN if w.0 == 27 => {
                    self.end_area(false);
                    return true;
                }
                WM_PAINT => {
                    paint::overlay(self);
                    return true;
                }
                _ => return false,
            }
            InvalidateRect(h, None, false);
            return true;
        }
        if h != self.hwnd {
            return false;
        }
        if msg != 0 && msg == self.tray.restart {
            if !self.refresh_tray(true)
                && !IsWindowVisible(h).as_bool()
                && self.overlay.is_invalid()
            {
                self.restore();
            }
            return true;
        }
        let (x, y) = pt(l);
        let p = (x * 96 / self.dpi as i32, y * 96 / self.dpi as i32);
        match msg {
            WM_PAINT => {
                paint::main(self);
                return true;
            }
            WM_MOUSEMOVE => {
                if self.hover == p {
                    return true;
                }
                self.hover = p;
            }
            WM_SYSCOMMAND if w.0 & 0xfff0 == SC_MINIMIZE as usize => {
                return self.hide_to_tray(true)
            }
            WM_SIZE if w.0 == SIZE_MINIMIZED as usize => return self.hide_to_tray(true),
            tray::CALLBACK if w.0 == 1 && self.overlay.is_invalid() => match l.0 as u32 {
                WM_LBUTTONUP => self.restore(),
                WM_RBUTTONUP => {
                    PostMessageW(h, tray::MENU, WPARAM(0), LPARAM(0));
                }
                _ => return true,
            },
            tray::COMMAND => self.tray_command(w.0),
            WM_LBUTTONUP => self.click(p.0, p.1),
            WM_HOTKEY if w.0 == 1 => {
                if self.page == Page::Key {
                    self.page = Page::Home
                } else {
                    self.toggle()
                }
            }
            WM_MOUSEWHEEL => {
                let delta = (w.0 >> 16) as i16;
                self.scroll = if delta > 0 {
                    self.scroll.saturating_sub(3)
                } else {
                    (self.scroll + 3).min(self.count().saturating_sub(ROWS))
                };
            }
            WM_KEYDOWN | WM_SYSKEYDOWN if self.page != Page::Home => self.keydown(w.0 as u32),
            WM_TIMER => {
                if IsIconic(h).as_bool() && self.run.is_none() {
                    return true;
                }
                self.tick();
                if let Some(job) = &self.run {
                    if let Some(at) = job.start {
                        let t = at.elapsed().as_secs();
                        let label = if job.stop.load(Ordering::Relaxed) {
                            "正在保存".to_string()
                        } else {
                            format!(
                                "● 录制中  {:02}:{:02}:{:02}  ·  轻录",
                                t / 3600,
                                t / 60 % 60,
                                t % 60
                            )
                        };
                        SetWindowTextW(h, &HSTRING::from(label));
                    }
                }
            }
            WM_DPICHANGED => {
                let r = *(l.0 as *const RECT);
                if let Ok((work, dpi, width, height)) = layout(
                    MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST),
                    (w.0 & 65535) as u32,
                ) {
                    self.dpi = dpi;
                    SetWindowPos(
                        h,
                        None,
                        r.left.min(work.right - width).max(work.left),
                        r.top.min(work.bottom - height).max(work.top),
                        width,
                        height,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            EXIT => {
                if let Some(job) = &mut self.run {
                    job.closing = true;
                    job.stop.store(true, Ordering::Relaxed);
                } else {
                    PostQuitMessage(0);
                }
            }
            _ => return false,
        }
        if matches!(
            msg,
            WM_TIMER | WM_HOTKEY | WM_LBUTTONUP | WM_KEYDOWN | WM_SYSKEYDOWN | tray::COMMAND | EXIT
        ) {
            if !self.refresh_tray(false)
                && !IsWindowVisible(h).as_bool()
                && self.overlay.is_invalid()
            {
                self.restore();
            }
        }
        if IsWindowVisible(h).as_bool() {
            InvalidateRect(h, None, false);
        }
        true
    }
}
unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == tray::MENU {
        tray::show_menu(h);
        return LRESULT(0);
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    if STATE.with(|s| {
        s.try_borrow_mut()
            .ok()
            .is_some_and(|mut a| a.as_mut().is_some_and(|u| u.handle(h, msg, w, l)))
    }) {
        return LRESULT(0);
    }
    if msg == WM_CLOSE {
        PostMessageW(h, EXIT, WPARAM(0), LPARAM(0));
        return LRESULT(0);
    }
    DefWindowProcW(h, msg, w, l)
}
unsafe fn app() -> Result<()> {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let inst: HINSTANCE = GetModuleHandleW(None)?.into();
    let icon =
        LoadIconW(inst, PCWSTR(101 as *const u16)).or_else(|_| LoadIconW(None, IDI_APPLICATION))?;
    for (class, cursor) in [(MAIN, IDC_ARROW), (OVER, IDC_CROSS)] {
        let wc = WNDCLASSW {
            hInstance: inst,
            hIcon: icon,
            hCursor: LoadCursorW(None, cursor)?,
            lpszClassName: class,
            lpfnWndProc: Some(proc),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::from_win32());
        }
    }
    let screen = monitors()
        .into_iter()
        .next()
        .ok_or_else(|| Error::new(E_FAIL, "没有找到显示器"))?;
    let (work, dpi, width, height) = layout(HMONITOR(screen.handle as _), GetDpiForSystem())?;
    let style = window_style();
    let h = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        MAIN,
        w!("轻录  ·  LightRec"),
        style,
        work.left + ((work.right - work.left - width) / 2).max(0),
        work.top + ((work.bottom - work.top - height) / 2 - 16).max(0),
        width,
        height,
        None,
        None,
        inst,
        None,
    )?;
    let mut ui = Ui::init(h, screen, dpi, tray::Tray::new(inst, icon));
    ui.refresh_tray(true);
    STATE.with(|s| *s.borrow_mut() = Some(ui));
    SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
    ShowWindow(h, SW_SHOW);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    STATE.with(|s| {
        if let Some(mut ui) = s.borrow_mut().take() {
            ui.tray.remove(h);
        }
    });
    UnregisterHotKey(h, 1);
    DestroyWindow(h);
    Ok(())
}
pub unsafe fn run() {
    let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    if let Err(e) = app() {
        message(HWND::default(), &e.to_string());
    }
    if init.is_ok() {
        CoUninitialize();
    }
}
