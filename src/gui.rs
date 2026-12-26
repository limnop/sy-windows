use crate::{circle, desktop};
use anyhow::{Result, ensure};
use qrcodegen::{QrCode, QrCodeEcc};
use std::{
    path::Path,
    ptr::{null, null_mut},
    sync::mpsc,
    time::Duration,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus},
        UI::WindowsAndMessaging::*,
    },
    w,
};

const PAIR_COMMAND: u32 = WM_APP + 10;
const JOIN: usize = 101;
const REGISTER: usize = 102;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn alert(owner: HWND, text: &str, flags: u32) -> i32 {
    unsafe { MessageBoxW(owner, wide(text).as_ptr(), w!("SyClip"), flags) }
}

pub(crate) fn report_error(error: &anyhow::Error) {
    alert(null_mut(), &format!("{error:#}"), MB_ICONERROR);
}

unsafe extern "system" fn pairing_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_COMMAND if wparam >> 16 == 0 && matches!(wparam, JOIN | REGISTER) => {
                PostMessageW(hwnd, PAIR_COMMAND, wparam, 0);
                0
            }
            WM_CLOSE => {
                PostMessageW(hwnd, PAIR_COMMAND, 0, 0);
                0
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

fn window(
    class: windows_sys::core::PCWSTR,
    title: windows_sys::core::PCWSTR,
    proc: WNDPROC,
    width: i32,
    height: i32,
) -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(null());
        let spec = WNDCLASSW {
            lpfnWndProc: proc,
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_WINDOW + 1) as HBRUSH,
            lpszClassName: class,
            ..Default::default()
        };
        ensure!(RegisterClassW(&spec) != 0, "无法注册 SyClip 窗口");
        let hwnd = CreateWindowExW(
            0,
            class,
            title,
            WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        ensure!(!hwnd.is_null(), "无法创建 SyClip 窗口");
        Ok(hwnd)
    }
}

fn control(
    parent: HWND,
    class: windows_sys::core::PCWSTR,
    text: &str,
    style: u32,
    id: usize,
    bounds: [i32; 4],
) -> HWND {
    let [x, y, width, height] = bounds;
    unsafe {
        let hwnd = CreateWindowExW(
            0,
            class,
            wide(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            width,
            height,
            parent,
            id as HMENU,
            GetModuleHandleW(null()),
            null(),
        );
        SendMessageW(
            hwnd,
            WM_SETFONT,
            GetStockObject(DEFAULT_GUI_FONT) as usize,
            1,
        );
        hwnd
    }
}

fn edit(parent: HWND, text: &str, y: i32, style: u32) -> HWND {
    control(
        parent,
        w!("EDIT"),
        text,
        WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32 | style,
        0,
        [142, y, 285, 25],
    )
}

fn contents(hwnd: HWND) -> String {
    unsafe {
        let mut text = vec![0; GetWindowTextLengthW(hwnd) as usize + 1];
        let len = GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32);
        String::from_utf16_lossy(&text[..len as usize])
            .trim()
            .to_owned()
    }
}

type PairResult = Result<Option<String>>;

pub(crate) fn pair(path: &Path) -> Result<bool> {
    let hwnd = window(
        w!("SyClip.Pair"),
        w!("SyClip · 配对"),
        Some(pairing_proc),
        468,
        330,
    )?;
    for (label, y) in [
        ("服务器", 17),
        ("证书指纹", 58),
        ("圈子名", 99),
        ("Aegis 验证码", 140),
    ] {
        control(hwnd, w!("STATIC"), label, 0, 0, [20, y + 4, 120, 23]);
    }
    let server = edit(hwnd, desktop::PRIMARY_SERVER, 17, 0);
    let pin = edit(hwnd, "", 58, 0);
    let user = edit(hwnd, "", 99, 0);
    let code = edit(hwnd, "", 140, ES_PASSWORD as u32 | ES_NUMBER as u32);
    let hint = control(
        hwnd,
        w!("STATIC"),
        "默认核心主服 syclip.limnop.com:7788（海外中继 sy.limnop.com:7788）均内置指纹。",
        0,
        0,
        [20, 180, 408, 36],
    );
    let join = control(
        hwnd,
        w!("BUTTON"),
        "加入已有同步圈",
        WS_TABSTOP,
        JOIN,
        [142, 226, 136, 31],
    );
    let register = control(
        hwnd,
        w!("BUTTON"),
        "创建同步圈",
        WS_TABSTOP,
        REGISTER,
        [291, 226, 136, 31],
    );
    let inputs = [server, pin, user, code, join, register];
    let mut pending: Option<mpsc::Receiver<PairResult>> = None;
    let mut msg = MSG::default();
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        SetFocus(user);
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.hwnd == hwnd && msg.message == PAIR_COMMAND {
                if pending.is_some() {
                    continue;
                }
                let action = msg.wParam;
                if action == 0 {
                    DestroyWindow(hwnd);
                    return Ok(false);
                }
                let server = contents(server);
                let mut pin = contents(pin);
                if (server.eq_ignore_ascii_case(desktop::PRIMARY_SERVER)
                    || server.eq_ignore_ascii_case(desktop::OVERSEAS_SERVER))
                    && pin.is_empty()
                {
                    pin = desktop::PRIMARY_SERVER_SHA256.into();
                }
                let user = contents(user);
                let code = contents(code);
                let path = path.to_owned();
                let (send, recv) = mpsc::channel();
                ensure!(SetTimer(hwnd, 1, 80, None) != 0, "无法启动配对");
                pending = Some(recv);
                for input in inputs {
                    EnableWindow(input, 0);
                }
                SetWindowTextW(hint, w!("正在连接服务器…"));
                std::thread::spawn(move || {
                    let result = (|| -> PairResult {
                        let rt = tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()?;
                        let (account, uri) = rt.block_on(async {
                            tokio::time::timeout(Duration::from_secs(25), async {
                                if action == JOIN {
                                    Ok::<_, anyhow::Error>((
                                        desktop::join(server, user, pin, code).await?,
                                        None,
                                    ))
                                } else {
                                    let (account, uri) =
                                        desktop::register(server, user, pin).await?;
                                    Ok((account, Some(uri)))
                                }
                            })
                            .await?
                        })?;
                        desktop::save_account(&path, &account)?;
                        Ok(uri)
                    })();
                    let _ = send.send(result);
                });
            } else if msg.hwnd == hwnd && msg.message == WM_TIMER {
                let result = match pending.as_ref().map(mpsc::Receiver::try_recv) {
                    Some(Ok(result)) => result,
                    Some(Err(mpsc::TryRecvError::Disconnected)) => {
                        Err(anyhow::anyhow!("配对工作已退出"))
                    }
                    _ => continue,
                };
                KillTimer(hwnd, 1);
                pending = None;
                match result {
                    Ok(uri) => {
                        DestroyWindow(hwnd);
                        if let Some(uri) = uri {
                            show_qr(&uri)?;
                        }
                        return Ok(true);
                    }
                    Err(error) => {
                        for input in inputs {
                            EnableWindow(input, 1);
                        }
                        SetWindowTextW(hint, w!("请检查配对信息后重试。"));
                        alert(hwnd, &format!("{error:#}"), MB_ICONERROR);
                    }
                }
            } else if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        DestroyWindow(hwnd);
    }
    Ok(false)
}

unsafe extern "system" fn qr_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if message == WM_PAINT {
            let qr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const QrCode;
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut paint);
            if let Some(qr) = qr.as_ref() {
                let scale = 360 / (qr.size() + 8);
                let left = (400 - qr.size() * scale) / 2;
                let black = GetStockObject(BLACK_BRUSH) as HBRUSH;
                for y in 0..qr.size() {
                    for x in 0..qr.size() {
                        if qr.get_module(x, y) {
                            FillRect(
                                dc,
                                &RECT {
                                    left: left + x * scale,
                                    top: 38 + y * scale,
                                    right: left + (x + 1) * scale,
                                    bottom: 38 + (y + 1) * scale,
                                },
                                black,
                            );
                        }
                    }
                }
            }
            EndPaint(hwnd, &paint);
            return 0;
        }
        if message == WM_CLOSE || (message == WM_COMMAND && wparam == 1) {
            PostMessageW(hwnd, PAIR_COMMAND, 0, 0);
            return 0;
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

fn show_qr(uri: &str) -> Result<()> {
    let qr = QrCode::encode_text(uri, QrCodeEcc::Medium)
        .map_err(|_| anyhow::anyhow!("二维码生成失败"))?;
    let hwnd = window(
        w!("SyClip.Qr"),
        w!("SyClip · 保存 Aegis 二维码"),
        Some(qr_proc),
        416,
        465,
    )?;
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, &qr as *const QrCode as isize) };
    control(
        hwnd,
        w!("STATIC"),
        "用 Aegis 扫码保存。二维码只显示这一次。",
        0,
        0,
        [24, 12, 365, 24],
    );
    control(
        hwnd,
        w!("BUTTON"),
        "已保存，关闭",
        WS_TABSTOP,
        1,
        [128, 389, 145, 30],
    );
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.hwnd == hwnd && msg.message == PAIR_COMMAND {
                break;
            }
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }
    }
    Ok(())
}

pub(crate) fn manage_circle(hwnd: HWND, action: u8) {
    let identity = match desktop::identity() {
        Ok(identity) => identity,
        Err(error) => {
            alert(hwnd, &format!("{error:#}"), MB_ICONERROR);
            return;
        }
    };
    let confirmation = if action == 1 {
        let (server, user, ..) = &identity;
        if alert(
            hwnd,
            &format!("注销 {server} 上的「{user}」？\n15 分钟后将永久删除同步圈及所有设备授权。"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) != IDYES
        {
            return;
        }
        user.clone()
    } else {
        String::new()
    };
    std::thread::spawn(move || {
        let result = (|| -> Result<String> {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            rt.block_on(async {
                tokio::time::timeout(
                    Duration::from_secs(25),
                    circle::request(identity, action, confirmation, None),
                )
                .await?
            })
        })();
        match result {
            Ok(status) => {
                alert(null_mut(), &status, MB_ICONINFORMATION);
            }
            Err(error) => report_error(&error),
        }
    });
}

pub(crate) const DASHBOARD_COMMAND: u32 = WM_APP + 11;

pub(crate) struct Dashboard {
    pub window: HWND,
    status: HWND,
    pause: HWND,
    username: HWND,
}

unsafe extern "system" fn dashboard_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_COMMAND if wparam >> 16 == 0 && (201..=206).contains(&wparam) => {
                PostMessageW(hwnd, DASHBOARD_COMMAND, wparam - 200, 0);
                0
            }
            WM_CLOSE => {
                ShowWindow(hwnd, SW_HIDE);
                0
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

impl Dashboard {
    pub fn new(server: &str, user: &str, username: &str) -> Result<Self> {
        let window = window(
            w!("SyClip.Dashboard"),
            w!("SyClip"),
            Some(dashboard_proc),
            474,
            286,
        )?;
        control(
            window,
            w!("STATIC"),
            &format!("圈子名  {user}"),
            0,
            0,
            [20, 19, 418, 24],
        );
        control(
            window,
            w!("STATIC"),
            &format!("服务器  {server}"),
            0,
            0,
            [20, 48, 418, 24],
        );
        let status = control(window, w!("STATIC"), "", 0, 0, [20, 77, 418, 24]);
        let pause = control(
            window,
            w!("BUTTON"),
            "",
            WS_TABSTOP,
            201,
            [20, 115, 132, 30],
        );
        for (id, label, bounds) in [
            (203, "查询同步圈状态", [164, 115, 132, 30]),
            (205, "撤销注销", [308, 115, 132, 30]),
            (204, "注销同步圈…", [20, 157, 132, 30]),
            (202, "退出 SyClip", [308, 157, 132, 30]),
        ] {
            control(window, w!("BUTTON"), label, WS_TABSTOP, id, bounds);
        }
        control(window, w!("STATIC"), "用户名", 0, 0, [20, 203, 67, 24]);
        let username = control(
            window, w!("EDIT"), username,
            WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32, 0, [91, 201, 205, 25],
        );
        control(window, w!("BUTTON"), "保存用户名", WS_TABSTOP, 206, [308, 198, 132, 30]);
        let dashboard = Self {
            window,
            status,
            pause,
            username,
        };
        dashboard.update(false, false);
        Ok(dashboard)
    }

    pub fn username(&self) -> String {
        contents(self.username)
    }

    pub fn username_result(&self, result: Result<()>) {
        match result {
            Ok(()) => {
                unsafe {
                    SetWindowTextW(self.username, wide(&self.username()).as_ptr());
                }
                alert(self.window, "用户名已保存，将用于新发出的同步内容。", MB_ICONINFORMATION);
            }
            Err(error) => {
                alert(self.window, &format!("保存用户名失败：{error:#}"), MB_ICONERROR);
            }
        }
    }

    pub fn update(&self, paused: bool, connected: bool) {
        let (status, action) = if paused {
            (w!("同步状态  已暂停"), w!("恢复同步"))
        } else if connected {
            (w!("同步状态  已连接"), w!("暂停同步"))
        } else {
            (w!("同步状态  连接中"), w!("暂停同步"))
        };
        unsafe {
            SetWindowTextW(self.status, status);
            SetWindowTextW(self.pause, action);
        }
    }

    pub fn show(&self) {
        unsafe {
            ShowWindow(self.window, SW_RESTORE);
            SetForegroundWindow(self.window);
        }
    }
}

impl Drop for Dashboard {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.window) };
    }
}
