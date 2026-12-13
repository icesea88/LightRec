use super::*;
pub(super) struct Replay {
    pub seconds: u32,
    pub folder: PathBuf,
    pub key: (u32, u32),
    pub bound: bool,
    pub saving: bool,
    pub note: String,
}
impl Replay {
    pub(super) unsafe fn new(hwnd: HWND, settings: &str) -> Self {
        let (seconds, key, path) = rolling_settings(settings);
        let folder = path
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| known(&FOLDERID_Videos).join("LightRec").join("Replays"));
        let bound = RegisterHotKey(hwnd, 3, MOD_NOREPEAT | HOT_KEY_MODIFIERS(key.0), key.1).is_ok();
        Self {
            seconds,
            folder,
            key,
            bound,
            saving: false,
            note: String::new(),
        }
    }
}
impl Ui {
    pub(super) fn rolling(&self) -> bool {
        self.run.as_ref().is_some_and(|r| r.replay.is_some())
    }
    pub(super) unsafe fn save_clip(&mut self) {
        if self.replay.saving {
            return;
        }
        if let Some(r) = &self.run {
            if let Some(save) = &r.replay {
                if r.start.is_some() && !r.stop.load(Ordering::Relaxed) {
                    self.replay.saving = true;
                    self.replay.note = "正在保存回放…".into();
                    save.store(true, Ordering::Release);
                }
                return;
            }
        }
        if self.page == Page::Home && self.overlay.is_invalid() && !self.shots.busy() {
            self.tab = Kind::Replay;
            self.replay.note = if self.run.is_some() {
                "请先停止普通录制，再开启回放"
            } else {
                "请先开启即时回放，之后再按快捷键保存"
            }
            .into();
            self.restore();
        }
    }
    pub(super) unsafe fn replay_click(&mut self, x: i32, y: i32) {
        let hit = |a, b, w, h| x >= a && y >= b && x < a + w && y < b + h;
        if hit(405, 502, 107, 40) {
            self.open_folder(Kind::Replay);
            return;
        }
        if hit(24, 550, 488, 52) {
            if self.rolling() {
                if x < 180 {
                    self.toggle(true)
                } else {
                    self.save_clip()
                }
            } else if self.run.is_none() {
                self.toggle(true)
            } else {
                self.tab = Kind::Video;
            }
            return;
        }
        if hit(405, 462, 107, 40) {
            if !self.hide_to_tray(true) {
                ShowWindow(self.hwnd, SW_MINIMIZE);
            }
            return;
        }
        if self.run.is_some() {
            return;
        }
        if hit(24, 502, 381, 40) {
            self.select_folder(Kind::Replay)
        } else if hit(24, 462, 370, 40) {
            self.page = Page::Key
        } else if hit(24, 234, 488, 106) {
            self.page = Page::Duration;
            self.typed.clear();
        } else if hit(24, 354, 488, 106) {
            self.tab = Kind::Video;
        }
    }
}
