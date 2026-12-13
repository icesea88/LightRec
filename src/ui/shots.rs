use super::*;
use crate::screenshot::{self, Source as ShotSource};
use std::thread::JoinHandle;

pub(super) struct Shots {
    pub mode: Mode,
    pub screen: Screen,
    pub window: Option<Window>,
    pub key: (u32, u32),
    pub bound: bool,
    pub folder: PathBuf,
    pub selecting: bool,
    pub return_to_panel: bool,
    pub capture_on_pick: bool,
    pub work: Option<JoinHandle<std::result::Result<PathBuf, String>>>,
    pub quitting: bool,
    pub note: String,
}
impl Shots {
    pub(super) unsafe fn new(hwnd: HWND, settings: &str, screen: Screen) -> Self {
        let (key, mode, path) = read_shot_settings(settings);
        let folder = path
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| known(&FOLDERID_Pictures).join("LightRec"));
        let bound = RegisterHotKey(hwnd, 2, MOD_NOREPEAT | HOT_KEY_MODIFIERS(key.0), key.1).is_ok();
        Self {
            mode: match mode {
                0 => Mode::Full,
                2 => Mode::Window,
                _ => Mode::Area,
            },
            screen,
            window: None,
            key,
            bound,
            folder,
            selecting: false,
            return_to_panel: false,
            capture_on_pick: false,
            work: None,
            quitting: false,
            note: String::new(),
        }
    }
    pub(super) fn busy(&self) -> bool {
        self.selecting || self.work.is_some()
    }
}
impl Ui {
    pub(super) unsafe fn shot_click(&mut self, x: i32, y: i32) {
        let hit = |a, b, w, h| x >= a && y >= b && x < a + w && y < b + h;
        if hit(24, 550, 488, 52) {
            self.start_shot();
            return;
        }
        if hit(405, 462, 107, 40) {
            if !self.hide_to_tray(true) {
                ShowWindow(self.hwnd, SW_MINIMIZE);
            }
            return;
        }
        if hit(405, 502, 107, 40) {
            self.open_folder(Kind::Shot);
            return;
        }
        if hit(24, 502, 381, 40) {
            self.select_folder(Kind::Shot);
            return;
        }
        if hit(24, 462, 370, 40) && self.run.is_none() {
            self.page = Page::Key;
            return;
        }
        if hit(40, 98, 148, 62) {
            self.shots.mode = Mode::Full;
        } else if hit(194, 98, 148, 62) {
            self.shots.mode = Mode::Area;
        } else if hit(348, 98, 148, 62)
            || (hit(34, 168, 468, 46) && self.shots.mode == Mode::Window)
        {
            self.shots.capture_on_pick = false;
            self.list(Page::Windows);
            return;
        } else if hit(34, 168, 468, 46) {
            self.list(Page::Screens);
            return;
        } else {
            return;
        }
        self.shots.note.clear();
        self.save();
    }

    pub(super) unsafe fn start_shot(&mut self) {
        if self.shots.busy()
            || self.shots.quitting
            || !self.overlay.is_invalid()
            || self.page != Page::Home
        {
            return;
        }
        self.shots.return_to_panel = IsWindowVisible(self.hwnd).as_bool();
        self.shots.note.clear();
        if self.shots.mode == Mode::Window {
            if let Some(win) = &self.shots.window {
                if Target::Window(win.id, win.pid).valid() {
                    self.launch_shot(ShotSource::Window(win.id, win.pid));
                    return;
                }
            }
            self.shots.window = None;
            self.tab = Kind::Shot;
            self.shots.capture_on_pick = true;
            self.restore();
            self.list(Page::Windows);
            return;
        }
        let s = &self.shots.screen;
        if !monitors()
            .iter()
            .any(|m| m.handle == s.handle && m.rect == s.rect)
        {
            self.tab = Kind::Shot;
            self.restore();
            message(self.hwnd, "显示设置已变化，请重新选择截图显示器。");
            self.list(Page::Screens);
            return;
        }
        if self.shots.mode == Mode::Area {
            self.shots.selecting = true;
            self.begin_area();
            if self.overlay.is_invalid() {
                self.shots.selecting = false;
            }
        } else {
            self.launch_shot(ShotSource::Desktop(s.rect));
        }
    }
    pub(super) unsafe fn finish_selection(&mut self, accept: bool) {
        self.shots.selecting = false;
        if let (true, Some(a)) = (accept, self.drag.take()) {
            let (x, y, w, h) = shot_rect(a, self.end);
            if w > 0 && h > 0 {
                let r = self.shots.screen.rect;
                self.launch_shot(ShotSource::Desktop(area_rect(
                    x + r.left,
                    y + r.top,
                    w as i32,
                    h as i32,
                )));
                return;
            }
        }
        if self.shots.return_to_panel {
            self.restore();
        }
    }
    unsafe fn launch_shot(&mut self, source: ShotSource) {
        let t = GetLocalTime();
        let path = self.shots.folder.join(format!(
            "Shot_{:04}{:02}{:02}_{:02}{:02}{:02}_{:03}.png",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
        ));
        if matches!(source, ShotSource::Desktop(_)) {
            ShowWindow(self.hwnd, SW_HIDE);
        }
        self.shots.work = Some(std::thread::spawn(move || screenshot::take(source, path)));
        SetTimer(self.hwnd, 2, 40, None);
    }
    pub(super) unsafe fn check_shot(&mut self) {
        if !self.shots.work.as_ref().is_some_and(|w| w.is_finished()) {
            return;
        }
        KillTimer(self.hwnd, 2);
        let result = self
            .shots
            .work
            .take()
            .unwrap()
            .join()
            .unwrap_or_else(|_| Err("截图线程异常退出".into()));
        if self.shots.return_to_panel
            && !IsWindowVisible(self.hwnd).as_bool()
            && !self.shots.quitting
        {
            ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        match result {
            Ok(path) => {
                let note = format!(
                    "截图已保存   {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
                self.shots.note = note.clone();
                if self.run.is_none() {
                    self.note = note;
                }
                if !IsWindowVisible(self.hwnd).as_bool()
                    || (self.run.is_some() && self.tab != Kind::Shot)
                {
                    self.notify("截图已保存", &path);
                }
            }
            Err(e) => {
                self.shots.note = "截图失败，请检查目标与保存目录".into();
                self.tab = Kind::Shot;
                self.restore();
                message(
                    self.hwnd,
                    &format!("截图失败。\n{e}\n\n{}", self.shots.folder.display()),
                );
            }
        }
        if self.shots.quitting && self.run.is_none() {
            PostQuitMessage(0);
        }
    }
}
