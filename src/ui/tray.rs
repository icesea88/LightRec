use super::*;
pub(super) const CALLBACK: u32 = WM_APP + 4;
pub(super) const MENU: u32 = WM_APP + 5;
pub(super) const COMMAND: u32 = WM_APP + 6;
pub(super) struct Tray {
    icon: HICON,
    recording: HICON,
    pub(super) restart: u32,
    pub(super) manual: bool,
    added: bool,
    last: String,
}
impl Tray {
    pub(super) unsafe fn new(inst: HINSTANCE, icon: HICON) -> Self {
        Self {
            icon,
            recording: LoadIconW(inst, PCWSTR(102 as *const u16)).unwrap_or(icon),
            restart: RegisterWindowMessageW(w!("TaskbarCreated")),
            manual: false,
            added: false,
            last: String::new(),
        }
    }
    fn data(hwnd: HWND) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        }
    }
    pub(super) unsafe fn remove(&mut self, hwnd: HWND) {
        Shell_NotifyIconW(NIM_DELETE, &Self::data(hwnd));
        self.added = false;
    }
}
impl Ui {
    pub(super) unsafe fn notify(&self, title: &str, path: &std::path::Path) {
        let mut data = Tray::data(self.hwnd);
        data.uFlags = NIF_INFO;
        for (p, c) in data.szInfoTitle[..63].iter_mut().zip(title.encode_utf16()) {
            *p = c
        }
        for (p, c) in data.szInfo[..255]
            .iter_mut()
            .zip(path.to_string_lossy().encode_utf16())
        {
            *p = c
        }
        Shell_NotifyIconW(NIM_MODIFY, &data);
    }
    pub(super) unsafe fn refresh_tray(&mut self, force: bool) -> bool {
        let state = match &self.run {
            None => "就绪".to_string(),
            Some(r) if r.stop.load(Ordering::Relaxed) => "正在保存".into(),
            Some(r) => match r.start {
                None => "准备录制".into(),
                Some(at) => {
                    let s = at.elapsed().as_secs();
                    format!("录制中 {:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
                }
            },
        };
        let key = if self.bound {
            key_label(self.key)
        } else {
            "快捷键未注册".into()
        };
        let state = if self.rolling() {
            state.replace("录制中", "回放中")
        } else {
            state
        };
        let key = if self.rolling() {
            if self.replay.bound {
                format!("保存 {}", key_label(self.replay.key))
            } else {
                "保存键未注册".into()
            }
        } else {
            format!("录屏 {key}")
        };
        let shot = if self.shots.bound {
            key_label(self.shots.key)
        } else {
            "未注册".into()
        };
        let tip = format!("轻录  ·  {state}  ·  {key}  ·  截图 {shot}");
        if !force && self.tray.added && self.tray.last == tip {
            return true;
        }
        let mut data = Tray::data(self.hwnd);
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = CALLBACK;
        data.hIcon = if self.run.is_some() {
            self.tray.recording
        } else {
            self.tray.icon
        };
        for (slot, ch) in data.szTip[..127].iter_mut().zip(tip.encode_utf16()) {
            *slot = ch
        }
        self.tray.added = Shell_NotifyIconW(NIM_MODIFY, &data).as_bool()
            || Shell_NotifyIconW(NIM_ADD, &data).as_bool();
        self.tray.last = tip;
        self.tray.added
    }
    pub(super) unsafe fn hide_to_tray(&mut self, manual: bool) -> bool {
        if !self.refresh_tray(true) {
            return false;
        }
        if manual {
            self.shots.return_to_panel = false;
        }
        self.tray.manual |= manual;
        self.page = Page::Home;
        ShowWindow(self.hwnd, SW_HIDE);
        true
    }
    pub(super) unsafe fn restore(&mut self) {
        self.tray.manual = false;
        ShowWindow(self.hwnd, SW_RESTORE);
        SetForegroundWindow(self.hwnd);
    }
    pub(super) unsafe fn tray_command(&mut self, cmd: usize) {
        if !self.overlay.is_invalid() {
            return;
        }
        match cmd {
            1 => self.restore(),
            2 if self.run.is_none() && self.page == Page::Home => self.toggle(false),
            3 if self.run.is_some() => self.toggle(false),
            4 => self.open_folder(Kind::Video),
            5 if self.run.is_none() => {
                self.restore();
                self.select_folder(Kind::Video)
            }
            7 => self.start_shot(),
            8 => self.open_folder(Kind::Shot),
            9 => self.save_clip(),
            10 => self.open_folder(Kind::Replay),
            11 if self.run.is_none() || self.rolling() => {
                self.tab = Kind::Replay;
                self.toggle(true)
            }
            6 => {
                PostMessageW(self.hwnd, EXIT, WPARAM(0), LPARAM(0));
            }
            _ => (),
        }
    }
}
// TrackPopupMenu runs a nested message loop. Release the UI borrow first so
// the recording timer can still receive completion events while it is open.
pub(super) unsafe fn show_menu(h: HWND) {
    let Ok(menu) = CreatePopupMenu() else { return };
    let built = STATE.with(|s| -> Result<()> {
        let a = s.try_borrow().ok();
        let Some(u) = a.as_ref().and_then(|v| v.as_ref()) else {
            return Ok(());
        };
        AppendMenuW(menu, MF_STRING, 1, w!("显示轻录"))?;
        AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
        if u.rolling() {
            AppendMenuW(
                menu,
                if u.replay.saving {
                    MF_GRAYED
                } else {
                    MF_STRING
                },
                9,
                w!("保存最近回放"),
            )?;
            AppendMenuW(menu, MF_STRING, 11, w!("关闭即时回放"))?;
        } else if let Some(job) = &u.run {
            if job.stop.load(Ordering::Relaxed) {
                AppendMenuW(menu, MF_GRAYED, 3, w!("正在保存…"))?
            } else {
                AppendMenuW(menu, MF_STRING, 3, w!("停止录制"))?
            }
        } else {
            AppendMenuW(
                menu,
                if u.page == Page::Home {
                    MF_STRING
                } else {
                    MF_GRAYED
                },
                2,
                w!("开始录制"),
            )?;
        }
        if u.run.is_none() {
            AppendMenuW(
                menu,
                if u.page == Page::Home {
                    MF_STRING
                } else {
                    MF_GRAYED
                },
                11,
                w!("开启即时回放"),
            )?;
        }
        AppendMenuW(
            menu,
            if u.page == Page::Home && !u.shots.busy() {
                MF_STRING
            } else {
                MF_GRAYED
            },
            7,
            w!("立即截图"),
        )?;
        AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
        AppendMenuW(menu, MF_STRING, 8, w!("打开截图目录"))?;
        AppendMenuW(menu, MF_STRING, 10, w!("打开回放目录"))?;
        AppendMenuW(menu, MF_STRING, 4, w!("打开录像目录"))?;
        AppendMenuW(
            menu,
            if u.run.is_none() {
                MF_STRING
            } else {
                MF_GRAYED
            },
            5,
            w!("更改录像目录…"),
        )?;
        AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
        AppendMenuW(
            menu,
            MF_STRING,
            6,
            if u.rolling() {
                w!("关闭回放并退出")
            } else if u.run.is_some() {
                w!("保存并退出")
            } else {
                w!("退出轻录")
            },
        )
    });
    let mut p = POINT::default();
    if built.is_ok() && GetCursorPos(&mut p).is_ok() {
        SetForegroundWindow(h);
        let id = TrackPopupMenu(
            menu,
            TPM_NONOTIFY | TPM_RETURNCMD | TPM_RIGHTBUTTON,
            p.x,
            p.y,
            0,
            h,
            None,
        )
        .0;
        PostMessageW(h, WM_NULL, WPARAM(0), LPARAM(0));
        if id > 0 {
            PostMessageW(h, COMMAND, WPARAM(id as usize), LPARAM(0));
        }
    }
    DestroyMenu(menu);
}
