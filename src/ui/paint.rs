use super::*;
const PAPER: u32 = 0xffffff;
const BG: u32 = 0xf3f5f9;
const INK: u32 = 0x162139;
const SUB: u32 = 0x59667d;
const BLUE: u32 = 0x2859dc;
const PALE: u32 = 0xe8efff;
const RED: u32 = 0xd73947;
fn rgb(c: u32) -> COLORREF {
    COLORREF((c & 255) << 16 | (c & 0xff00) | ((c >> 16) & 255))
}
struct Canvas {
    dc: HDC,
    dpi: u32,
}
impl Canvas {
    fn s(&self, v: i32) -> i32 {
        scale(v, self.dpi)
    }
    unsafe fn tile(&self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32) {
        let dc = self.dc;
        let brush = CreateSolidBrush(rgb(c));
        let old = SelectObject(dc, brush);
        let pen = SelectObject(dc, GetStockObject(NULL_PEN));
        RoundRect(
            dc,
            self.s(x),
            self.s(y),
            self.s(x + w) + 1,
            self.s(y + h) + 1,
            self.s(r * 2),
            self.s(r * 2),
        );
        SelectObject(dc, pen);
        SelectObject(dc, old);
        DeleteObject(brush);
    }
    unsafe fn text(
        &self,
        txt: &str,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        size: i32,
        c: u32,
        bold: bool,
        center: bool,
    ) {
        let mut rect = area_rect(self.s(x), self.s(y), self.s(w), self.s(h));
        let mut t: Vec<_> = txt.encode_utf16().collect();
        let font = CreateFontW(
            -self.s(size),
            0,
            0,
            0,
            if bold { 650 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as _,
            0,
            0,
            CLEARTYPE_QUALITY.0 as _,
            0,
            w!("Microsoft YaHei UI"),
        );
        let old = SelectObject(self.dc, font);
        SetBkMode(self.dc, TRANSPARENT);
        SetTextColor(self.dc, rgb(c));
        DrawTextW(
            self.dc,
            &mut t,
            &mut rect,
            DT_VCENTER
                | DT_SINGLELINE
                | if txt.contains('\\') {
                    DT_PATH_ELLIPSIS | DT_END_ELLIPSIS
                } else {
                    DT_END_ELLIPSIS
                }
                | DT_NOPREFIX
                | if center { DT_CENTER } else { DT_LEFT },
        );
        SelectObject(self.dc, old);
        DeleteObject(font);
    }
    unsafe fn btn(&self, u: &Ui, label: &str, x: i32, y: i32, w: i32, h: i32, on: bool) {
        let (a, b) = u.hover;
        let hot = a >= x && a < x + w && b >= y && b < y + h && u.run.is_none();
        let color = if on {
            if hot {
                0xd8e5ff
            } else {
                PALE
            }
        } else if hot {
            0xe8ecf4
        } else {
            0xf4f6fa
        };
        self.tile(x, y, w, h, 8, color);
        self.text(label, x, y, w, h, 14, if on { BLUE } else { SUB }, on, true);
    }
    unsafe fn home(&self, u: &Ui) {
        let rec = u.run.as_ref();
        let mut time = 0;
        let status = if let Some(r) = rec {
            if let Some(at) = r.start {
                time = at.elapsed().as_secs();
            }
            if r.stop.load(Ordering::Relaxed) {
                "正在保存"
            } else if r.start.is_some() {
                "录制中"
            } else {
                "准备中"
            }
        } else {
            "就绪"
        };
        let color = if rec.is_some() { RED } else { 0x098161 };
        self.tile(24, 22, 40, 40, 12, BLUE);
        self.tile(31, 32, 26, 20, 6, PAPER);
        self.tile(38, 36, 12, 12, 6, BLUE);
        self.text("轻录", 76, 19, 60, 44, 23, INK, true, false);
        self.text("LightRec", 134, 23, 108, 40, 16, SUB, false, false);
        self.tile(302, 38, 8, 8, 4, color);
        self.text(status, 318, 24, 68, 36, 14, color, true, false);
        self.text(
            &format!("{:02}:{:02}:{:02}", time / 3600, time / 60 % 60, time % 60),
            390,
            21,
            122,
            40,
            22,
            INK,
            true,
            true,
        );
        self.tile(24, 82, 488, 140, 15, PAPER);
        for (i, (m, name)) in [
            (Mode::Full, "全屏"),
            (Mode::Area, "框选区域"),
            (Mode::Window, "指定窗口"),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 40 + i as i32 * 154;
            let on = m == u.mode;
            let c = if on { BLUE } else { SUB };
            let (a, b) = u.hover;
            let fill = if on {
                PALE
            } else if a >= x && a < x + 148 && (98..160).contains(&b) && rec.is_none() {
                0xe8ecf4
            } else {
                0xf4f6fa
            };
            self.tile(x, 98, 148, 62, 10, fill);
            let p = x + if i == 0 { 40 } else { 24 };
            self.tile(p, if i == 0 { 118 } else { 120 }, 24, 18, 4, c);
            self.tile(
                p + 2,
                if i == 0 {
                    120
                } else if i == 1 {
                    122
                } else {
                    126
                },
                20,
                if i == 2 { 10 } else { 14 },
                2,
                fill,
            );
            match i {
                0 => self.tile(p + 5, 138, 14, 2, 1, c),
                1 => {
                    self.tile(p + 7, 119, 10, 20, 0, fill);
                    self.tile(p - 1, 126, 26, 6, 0, fill);
                }
                _ => self.tile(p + 3, 122, 3, 2, 1, fill),
            }
            self.text(name, p + 33, 98, 90, 62, 16, c, true, false);
        }
        let (label, action) = match u.mode {
            Mode::Full => (u.screen.label.clone(), "切换显示器"),
            Mode::Area => (
                u.area
                    .map(|(x, y, w, h)| format!("区域  {w} × {h}   ·   起点  {x}, {y}"))
                    .unwrap_or_default(),
                "重新框选",
            ),
            Mode::Window => (
                u.window
                    .as_ref()
                    .map(|w| w.label.clone())
                    .unwrap_or_default(),
                "更换窗口",
            ),
        };
        self.text(&label, 44, 169, 340, 42, 14, INK, false, false);
        self.text(action, 395, 169, 102, 42, 14, BLUE, true, true);
        self.tile(24, 234, 488, 108, 15, PAPER);
        self.tile(24, 354, 488, 106, 15, PAPER);
        for (y, label) in [
            (246, "帧率 (fps)"),
            (292, "画质"),
            (366, "电脑声音"),
            (410, "麦克风"),
        ] {
            self.text(label, 44, y, 108, 36, 15, INK, true, false);
        }
        let rate = if matches!(u.fps, 30 | 60) {
            "自定义".to_string()
        } else {
            format!("{} fps", u.fps)
        };
        let apps = if u.sound == Sound::Only {
            format!("已选 {} 项", u.chosen.len())
        } else {
            "选择应用".into()
        };
        for i in 0..3 {
            let x = 156 + i as i32 * 116;
            self.btn(
                u,
                ["30", "60", &rate][i],
                x,
                246,
                108,
                36,
                i == match u.fps {
                    30 => 0,
                    60 => 1,
                    _ => 2,
                },
            );
            self.btn(
                u,
                ["标准", "高清", "超清"][i],
                x,
                292,
                108,
                36,
                u.level == i,
            );
            self.btn(
                u,
                ["全部", &apps, "关闭"][i],
                x,
                366,
                108,
                36,
                u.sound == [Sound::All, Sound::Only, Sound::None][i],
            );
        }
        self.text(
            if u.mic {
                "录入默认输入设备"
            } else {
                "不录入麦克风"
            },
            162,
            410,
            252,
            36,
            14,
            SUB,
            false,
            false,
        );
        self.tile(448, 416, 44, 24, 12, if u.mic { BLUE } else { 0xbac3d2 });
        self.tile(if u.mic { 471 } else { 451 }, 419, 18, 18, 9, PAPER);
        self.text("录制快捷键", 28, 464, 100, 36, 14, SUB, false, false);
        self.text(
            &if u.bound {
                key_label(u.key)
            } else {
                "未注册 · 点击修改".into()
            },
            133,
            464,
            268,
            36,
            15,
            if u.bound { INK } else { RED },
            true,
            false,
        );
        self.text("收至托盘", 405, 464, 106, 36, 14, BLUE, true, true);
        self.text("保存到", 28, 504, 80, 36, 14, SUB, false, false);
        self.text(
            &u.folder.to_string_lossy(),
            107,
            504,
            214,
            36,
            14,
            INK,
            false,
            false,
        );
        self.text(
            "更改目录",
            323,
            504,
            82,
            36,
            14,
            if rec.is_none() { BLUE } else { SUB },
            true,
            true,
        );
        self.text("打开目录", 405, 504, 106, 36, 14, BLUE, true, true);
        let hot = (24..512).contains(&u.hover.0) && (550..602).contains(&u.hover.1);
        self.tile(
            24,
            550,
            488,
            52,
            12,
            if rec.is_some() {
                RED
            } else if hot {
                0x1e48c2
            } else {
                BLUE
            },
        );
        self.tile(211, 568, 16, 16, if rec.is_some() { 3 } else { 8 }, PAPER);
        self.text(
            if rec.is_some() {
                "停止录制"
            } else {
                "开始录制"
            },
            238,
            550,
            105,
            52,
            18,
            PAPER,
            true,
            false,
        );
        let note = if rec.is_some() {
            format!(
                "进程内存 {}   ·   目标 {} fps   ·   MP4 / H.264",
                memory(false),
                u.fps
            )
        } else if !u.note.is_empty() {
            u.note.clone()
        } else if u.mode == Mode::Window {
            "可被其他窗口遮挡，最小化可能使画面暂停".into()
        } else {
            "MP4    ·    H.264    ·    最小化后可在系统托盘中控制录制".into()
        };
        self.text(&note, 24, 606, 488, 32, 13, SUB, false, true);
    }
    unsafe fn page(&self, u: &Ui) {
        let (name, hint) = match u.page {
            Page::Apps => (
                "选择应用声音",
                "仅录入勾选进程及其子进程。音频会话排在前面。",
            ),
            Page::Windows => ("选择窗口", "可以被其他窗口遮挡。请先还原最小化的窗口。"),
            Page::Screens => (
                "选择显示器",
                "切换后可以直接全屏录制，或在该屏幕上框选区域。",
            ),
            Page::Rate => ("自定义帧率", "键入 1 到 120 之间的整数，按回车确认。"),
            _ => ("录制快捷键", "请按下新的快捷键。按 Esc 取消。"),
        };
        self.text(name, 26, 18, 470, 40, 23, INK, true, false);
        self.text(hint, 26, 58, 488, 30, 14, SUB, false, false);
        self.tile(24, 99, 488, 405, 14, PAPER);
        self.btn(u, "返回", 24, 568, 116, 50, false);
        if u.page == Page::Key {
            self.text(
                &format!("当前按键    {}", key_label(u.key)),
                44,
                165,
                448,
                54,
                18,
                SUB,
                false,
                true,
            );
            self.text("等待按键…", 44, 228, 448, 100, 32, BLUE, true, true);
            self.text(
                "可用功能键或组合键，例如 Ctrl + Shift + R",
                38,
                348,
                460,
                36,
                15,
                INK,
                false,
                true,
            );
            return;
        }
        if u.page == Page::Rate {
            self.text(
                &format!(
                    "{} fps",
                    if u.typed.is_empty() {
                        u.fps.to_string()
                    } else {
                        u.typed.clone()
                    }
                ),
                44,
                128,
                448,
                96,
                38,
                BLUE,
                true,
                true,
            );
            for (i, n) in ["15", "24", "30", "48", "60", "120"].iter().enumerate() {
                self.btn(
                    u,
                    n,
                    48 + i as i32 % 3 * 150,
                    260 + i as i32 / 3 * 64,
                    138,
                    52,
                    *n == u.typed,
                );
            }
            self.text(
                "实际帧率受显示器刷新率和编码性能影响",
                44,
                409,
                448,
                44,
                14,
                SUB,
                false,
                true,
            );
        } else {
            if u.count() == 0 {
                self.text(
                    "暂无可选项，请先打开目标应用",
                    34,
                    242,
                    468,
                    70,
                    16,
                    SUB,
                    false,
                    true,
                );
            }
            for i in u.scroll..(u.scroll + ROWS).min(u.count()) {
                let y = 99 + 45 * (i - u.scroll) as i32;
                let (label, on) = match u.page {
                    Page::Apps => {
                        let a = &u.apps[i];
                        (
                            format!(
                                "{}    ·    PID {}{}",
                                a.name,
                                a.pid,
                                if a.active {
                                    "    ·    音频会话"
                                } else {
                                    ""
                                }
                            ),
                            u.draft.contains(&a.pid),
                        )
                    }
                    Page::Windows => (
                        u.windows[i].label.clone(),
                        u.window.as_ref().is_some_and(|v| v.id == u.windows[i].id),
                    ),
                    _ => (
                        u.monitors[i].label.clone(),
                        u.monitors[i].handle == u.screen.handle,
                    ),
                };
                let hot = (24..512).contains(&u.hover.0) && (y..y + 45).contains(&u.hover.1);
                if hot || on {
                    self.tile(29, y + 2, 478, 41, 9, if on { PALE } else { BG });
                }
                if u.page == Page::Apps {
                    self.tile(43, y + 13, 19, 19, 5, if on { BLUE } else { 0xbac4d8 });
                    if on {
                        self.text("✓", 42, y, 21, 45, 15, PAPER, true, true);
                    } else {
                        self.tile(45, y + 15, 15, 15, 3, PAPER);
                    }
                }
                let x = if u.page == Page::Apps { 74 } else { 44 };
                self.text(
                    &label,
                    x,
                    y,
                    493 - x,
                    45,
                    15,
                    if on { BLUE } else { INK },
                    on,
                    false,
                );
            }
            if u.count() > ROWS {
                self.btn(u, "上一页", 155, 568, 90, 50, false);
                self.btn(u, "下一页", 251, 568, 90, 50, false);
                self.text(
                    &format!(
                        "{}–{} / {}",
                        u.scroll + 1,
                        (u.scroll + ROWS).min(u.count()),
                        u.count()
                    ),
                    155,
                    504,
                    186,
                    24,
                    12,
                    SUB,
                    false,
                    true,
                );
            }
        }
        self.tile(363, 568, 149, 50, 10, BLUE);
        self.text(
            match u.page {
                Page::Apps | Page::Rate => "确定",
                _ => "刷新",
            },
            363,
            568,
            149,
            50,
            16,
            PAPER,
            true,
            true,
        );
    }
}
pub unsafe fn main(u: &Ui) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(u.hwnd, &mut ps);
    let mut rc = RECT::default();
    GetClientRect(u.hwnd, &mut rc);
    if rc.right > 0 && rc.bottom > 0 {
        let mem = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, rc.right, rc.bottom);
        let old = SelectObject(mem, bitmap);
        let c = Canvas {
            dc: mem,
            dpi: u.dpi,
        };
        c.tile(0, 0, WIDTH + 2, HEIGHT + 2, 0, BG);
        if u.page == Page::Home {
            c.home(u)
        } else {
            c.page(u)
        }
        BitBlt(dc, 0, 0, rc.right, rc.bottom, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old);
        DeleteObject(bitmap);
        DeleteDC(mem);
    }
    EndPaint(u.hwnd, &ps);
}
pub unsafe fn overlay(u: &Ui) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(u.overlay, &mut ps);
    let mut rc = RECT::default();
    GetClientRect(u.overlay, &mut rc);
    let c = Canvas { dc, dpi: 96 };
    c.tile(0, 0, rc.right, rc.bottom, 0, 0x0a1324);
    if let Some(a) = u.drag {
        let (x, y, w, h) = even_rect(a, u.end);
        c.tile(x - 2, y - 2, w as i32 + 4, h as i32 + 4, 0, 0xa6fdff);
        if w > 0 && h > 0 {
            c.tile(x, y, w as i32, h as i32, 0, 0xff00ff);
        }
        let fy = if y >= 46 {
            y - 42
        } else {
            (y + h as i32 + 4).min(rc.bottom - 40)
        };
        let fx = x.min(rc.right - 204).max(0);
        c.tile(fx, fy, 200, 38, 6, 0x06112b);
        c.text(
            &format!("{w} × {h} px"),
            fx,
            fy,
            200,
            38,
            19,
            PAPER,
            true,
            true,
        );
    } else {
        c.text(
            "拖动鼠标框选区域    ·    Esc 或右键取消",
            0,
            rc.bottom / 2 - 36,
            rc.right,
            72,
            24,
            PAPER,
            true,
            true,
        );
    }
    EndPaint(u.overlay, &ps);
}
