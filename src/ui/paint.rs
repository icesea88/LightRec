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
                if u.rolling() {
                    "回放中"
                } else {
                    "录制中"
                }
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
        self.tile(128, 21, 186, 42, 11, 0xe5eaf3);
        for (i, (kind, name)) in [
            (Kind::Video, "录屏"),
            (Kind::Shot, "截图"),
            (Kind::Replay, "回放"),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 130 + i as i32 * 62;
            let on = kind == u.tab;
            if on {
                self.tile(x, 24, 58, 36, 9, PAPER);
            }
            self.text(
                name,
                x,
                24,
                58,
                36,
                15,
                if on { BLUE } else { SUB },
                true,
                true,
            );
        }
        self.tile(326, 38, 8, 8, 4, color);
        self.text(status, 340, 24, 60, 36, 14, color, true, false);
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
        let shot = u.tab == Kind::Shot;
        let mode = if shot { u.shots.mode } else { u.mode };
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
            let on = m == mode;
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
        let (label, action) = match mode {
            Mode::Full | Mode::Area if shot => (u.shots.screen.label.clone(), "切换显示器"),
            Mode::Window if shot => (
                u.shots
                    .window
                    .as_ref()
                    .map(|v| v.label.clone())
                    .unwrap_or_else(|| "请先选择需要截图的窗口".into()),
                "选择窗口",
            ),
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
        if shot {
            self.shot_options(u);
        } else if u.tab == Kind::Replay {
            self.replay_options(u);
        } else {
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
        }
        let (key, bound, _) = u.shortcut();
        self.text(
            match u.tab {
                Kind::Video => "录制快捷键",
                Kind::Shot => "截图快捷键",
                Kind::Replay => "保存回放按键",
            },
            28,
            464,
            102,
            36,
            14,
            SUB,
            false,
            false,
        );
        self.text(
            &if bound {
                key_label(key)
            } else {
                "未注册 · 点击修改".into()
            },
            133,
            464,
            268,
            36,
            15,
            if bound { INK } else { RED },
            true,
            false,
        );
        self.text("收至托盘", 405, 464, 106, 36, 14, BLUE, true, true);
        self.text("保存到", 28, 504, 80, 36, 14, SUB, false, false);
        self.text(
            &u.folder_for(u.tab).to_string_lossy(),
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
        if u.tab != Kind::Video || u.rolling() {
            let mut left = 24;
            let (title, note) = match u.tab {
                Kind::Shot => (
                    if u.shots.busy() {
                        "正在截图…"
                    } else {
                        match mode {
                            Mode::Area => "开始框选",
                            Mode::Full => "截取全屏",
                            Mode::Window => "截取窗口",
                        }
                    },
                    if u.shots.note.is_empty() {
                        "PNG   ·   原始分辨率   ·   按快捷键也可截图"
                    } else {
                        &u.shots.note[..]
                    },
                ),
                Kind::Replay => {
                    let title = if u.rolling() {
                        self.tile(24, 550, 148, 52, 12, 0xffe5ea);
                        self.text("关闭回放", 24, 550, 148, 52, 16, RED, true, true);
                        left = 184;
                        if u.replay.saving {
                            "正在保存…"
                        } else {
                            "保存最近回放"
                        }
                    } else if rec.is_some() {
                        "返回录屏"
                    } else {
                        "开启即时回放"
                    };
                    (
                        title,
                        if !u.replay.note.is_empty() {
                            &u.replay.note[..]
                        } else if u.rolling() {
                            "关闭前请先保存需要的回放，未保存的片段将被清理"
                        } else if rec.is_some() {
                            "请先停止普通录制，再开启回放"
                        } else {
                            "开启后循环缓存到临时目录，关闭后自动清理"
                        },
                    )
                }
                Kind::Video => ("管理即时回放", "回放已开启，关闭后可开始普通录制"),
            };
            self.tile(
                left,
                550,
                512 - left,
                52,
                12,
                if hot { 0x1e48c2 } else { BLUE },
            );
            self.text(title, left, 550, 512 - left, 52, 18, PAPER, true, true);
            self.text(note, 24, 606, 488, 32, 13, SUB, false, true);
            return;
        }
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
    unsafe fn shot_options(&self, u: &Ui) {
        self.tile(24, 234, 488, 226, 15, PAPER);
        let (title, hint) = match u.shots.mode {
            Mode::Area => ("拖动框选，松开保存", "按 Esc 或鼠标右键取消。"),
            Mode::Full => ("截取所选显示器", "截图时会自动隐藏轻录面板。"),
            Mode::Window => ("仅截取目标窗口", "窗口可被遮挡，请勿最小化。"),
        };
        self.tile(44, 254, 448, 119, 12, PALE);
        self.tile(65, 291, 54, 42, 9, BLUE);
        self.tile(79, 285, 25, 12, 4, BLUE);
        self.tile(79, 299, 26, 26, 13, PAPER);
        self.tile(84, 304, 16, 16, 8, BLUE);
        self.tile(105, 296, 7, 5, 2, PAPER);
        self.text(title, 142, 271, 333, 44, 19, INK, true, false);
        self.text(hint, 142, 314, 338, 38, 14, SUB, false, false);
        self.text("图片格式", 44, 393, 110, 44, 15, INK, true, false);
        self.text(
            "PNG   ·   无损保存",
            168,
            393,
            312,
            44,
            15,
            BLUE,
            true,
            false,
        );
    }
    unsafe fn replay_options(&self, u: &Ui) {
        self.tile(24, 234, 488, 108, 15, PAPER);
        let sec = u.replay.seconds;
        let active = u.rolling();
        self.text("回放时长", 44, 248, 100, 38, 15, INK, true, false);
        let duration = if active {
            let t = u
                .run
                .as_ref()
                .and_then(|j| j.start)
                .map_or(0, |at| at.elapsed().as_secs().min(sec as u64));
            format!("已缓存 {t} / {sec} 秒")
        } else {
            format!("最近 {sec} 秒")
        };
        self.text(&duration, 152, 246, 230, 42, 18, BLUE, true, false);
        self.text(
            if active { "缓存中" } else { "自定义" },
            390,
            248,
            100,
            38,
            14,
            if active { SUB } else { BLUE },
            true,
            true,
        );
        let (w, h) = match u.mode {
            Mode::Full => (
                (u.screen.rect.right - u.screen.rect.left) as u32,
                (u.screen.rect.bottom - u.screen.rect.top) as u32,
            ),
            Mode::Area => u.area.map_or((0, 0), |v| (v.2, v.3)),
            Mode::Window => (0, 0),
        };
        let hint = if w > 0 && h > 0 {
            let mib = (bitrate(w, h, u.fps, u.level) as u64 + 192000) * sec as u64 / 8388608;
            format!("预计缓存约 {} MiB   ·   保存时需额外空间", mib.max(1))
        } else {
            "使用系统临时目录，实际占用随画面大小变化".into()
        };
        self.text(&hint, 44, 291, 450, 36, 14, SUB, false, false);
        self.tile(24, 354, 488, 106, 15, PAPER);
        self.text("画质与声音", 44, 364, 180, 38, 15, INK, true, false);
        self.text(
            if u.run.is_none() {
                "去录屏页调整"
            } else {
                "沿用录屏设置"
            },
            330,
            364,
            158,
            38,
            14,
            if u.run.is_none() { BLUE } else { SUB },
            true,
            true,
        );
        let desc = format!(
            "{} fps   ·   {}   ·   {}   ·   麦克风{}",
            u.fps,
            ["标准", "高清", "超清"][u.level],
            match u.sound {
                Sound::All => "系统声音",
                Sound::Only => "指定应用",
                Sound::None => "无电脑声音",
            },
            if u.mic { "开" } else { "关" }
        );
        self.text(&desc, 44, 403, 450, 38, 14, SUB, false, false);
    }
    unsafe fn page(&self, u: &Ui) {
        let (name, hint) = match u.page {
            Page::Apps => (
                "选择应用声音",
                "仅录入勾选进程及其子进程。音频会话排在前面。",
            ),
            Page::Windows if u.tab == Kind::Shot && u.shots.capture_on_pick => {
                ("选择截图窗口", "点选后立即截图。按 Esc 取消。")
            }
            Page::Windows => ("选择窗口", "可以被其他窗口遮挡。请先还原最小化的窗口。"),
            Page::Screens => ("选择显示器", "选择要使用的显示器，支持全屏和框选区域。"),
            Page::Rate => ("自定义帧率", "键入 1 到 120 之间的整数，按回车确认。"),
            Page::Duration => ("自定义回放时长", "输入 1 到 3600 之间的秒数，按回车确认。"),
            Page::Key if u.tab == Kind::Shot => ("截图快捷键", "请按下新的快捷键。按 Esc 取消。"),
            Page::Key if u.tab == Kind::Replay => (
                "保存回放快捷键",
                "回放开启后，按此键保存最近的视频。按 Esc 取消。",
            ),
            _ => ("录制快捷键", "请按下新的快捷键。按 Esc 取消。"),
        };
        self.text(name, 26, 18, 470, 40, 23, INK, true, false);
        self.text(hint, 26, 58, 488, 30, 14, SUB, false, false);
        self.tile(24, 99, 488, 405, 14, PAPER);
        self.btn(u, "返回", 24, 568, 116, 50, false);
        if u.page == Page::Key {
            self.text(
                &format!("当前按键    {}", key_label(u.shortcut().0)),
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
        if matches!(u.page, Page::Rate | Page::Duration) {
            let duration = u.page == Page::Duration;
            self.text(
                &format!(
                    "{} {}",
                    if u.typed.is_empty() {
                        if duration { u.replay.seconds } else { u.fps }.to_string()
                    } else {
                        u.typed.clone()
                    },
                    if duration { "秒" } else { "fps" }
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
            for (i, n) in u.presets().iter().enumerate() {
                self.btn(
                    u,
                    &n.to_string(),
                    48 + i as i32 % 3 * 150,
                    260 + i as i32 / 3 * 64,
                    138,
                    52,
                    n.to_string() == u.typed,
                );
            }
            self.text(
                if duration {
                    "时长越长，临时磁盘占用越高"
                } else {
                    "实际帧率受显示器刷新率和编码性能影响"
                },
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
                        (if u.tab == Kind::Shot {
                            &u.shots.window
                        } else {
                            &u.window
                        })
                        .as_ref()
                        .is_some_and(|v| v.id == u.windows[i].id),
                    ),
                    _ => (
                        u.monitors[i].label.clone(),
                        u.monitors[i].handle
                            == if u.tab == Kind::Shot {
                                u.shots.screen.handle
                            } else {
                                u.screen.handle
                            },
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
                Page::Apps | Page::Rate | Page::Duration => "确定",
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
        let (x, y, w, h) = if u.shots.selecting {
            shot_rect(a, u.end)
        } else {
            even_rect(a, u.end)
        };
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
            if u.shots.selecting {
                "拖动框选，松开截图    ·    Esc 或右键取消"
            } else {
                "拖动鼠标框选区域    ·    Esc 或右键取消"
            },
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
