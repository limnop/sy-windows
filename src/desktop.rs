use crate::{
    net,
    transfer::{self, Event},
};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    ptr::{null, null_mut},
    time::Duration,
};
use sy_proto::Frame;
use tokio::{sync::watch, time::timeout};
use windows_sys::Win32::{
    Foundation::*,
    Security::Cryptography::*,
    System::{DataExchange::*, LibraryLoader::*, Memory::*},
    UI::WindowsAndMessaging::*,
};

#[derive(Serialize, Deserialize)]
struct Account {
    server: String,
    pin: [u8; 32],
    user: String,
    device: [u8; 16],
    token: [u8; 32],
    key: [u8; 32],
}

fn protect(mut bytes: Vec<u8>, encrypt: bool) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into()?,
        pbData: bytes.as_mut_ptr(),
    };
    unsafe {
        let mut out = std::mem::zeroed();
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        ensure!(ok != 0, "DPAPI failed");
        let result = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}

async fn join(server: String, user: String, pin: String) -> Result<Account> {
    let user = sy_proto::validate_username(&user).map_err(anyhow::Error::msg)?;
    let mut fp = [0; 32];
    hex::decode_to_slice(pin.replace(':', ""), &mut fp)?;
    let device = sy_proto::random_bytes()?;
    let code = rpassword::prompt_password("TOTP: ")?;
    ensure!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()));
    let (mut ws, _) = net::connect(&server, fp).await?;
    net::hello(&mut ws, device).await?;
    let (token, key) = net::join_circle(&mut ws, &user, &code, "Windows").await?;
    Ok(Account {
        server,
        user,
        pin: fp,
        device,
        token,
        key,
    })
}

const STATUS: u32 = WM_APP + 3;
const REMOTE: u32 = WM_APP + 1;
async fn session(
    a: &Account,
    hwnd: usize,
    local: &mut watch::Receiver<String>,
    remote: &watch::Sender<(u32, String)>,
) -> Result<()> {
    let mut ws = timeout(Duration::from_secs(20), async {
        let (mut ws, _) = net::connect(&a.server, a.pin).await?;
        let nonce = net::hello(&mut ws, a.device).await?;
        net::auth(&mut ws, &a.token, &nonce, a.device, &a.user).await?;
        anyhow::Ok(ws)
    })
    .await??;
    local.borrow_and_update();
    unsafe {
        PostMessageW(hwnd as HWND, STATUS, 1, 0);
    }
    let mut rx = transfer::Receiver::default();
    let mut heartbeat = tokio::time::interval(Duration::from_secs(25));
    let mut last = std::time::Instant::now();
    let mut seq = 0;
    loop {
        let frames = tokio::select! {
            _ = heartbeat.tick() => {
                ensure!(last.elapsed().as_secs() < 90);
                vec![Frame::Ping]
            }
            changed = local.changed() => {
                changed?;
                transfer::encode(&a.key, a.device, &local.borrow_and_update())?
            }
            frame = net::recv(&mut ws) => {
                let frame = frame?;
                last = std::time::Instant::now();
                if matches!(frame, Frame::ClipStart { .. }) {
                    seq = unsafe { GetClipboardSequenceNumber() };
                }
                match rx.feed(&a.key, frame)? {
                    Event::Reply(f) => vec![f],
                    Event::Text(s) => {
                        remote.send_replace((seq,s));
                        unsafe { PostMessageW(hwnd as HWND, REMOTE, 0, 0); }
                        continue
                    }
                    Event::None => continue
                }
            }
        };
        for f in frames {
            timeout(Duration::from_secs(10), net::send(&mut ws, &f)).await??
        }
    }
}

const UNICODE: u32 = 13;
struct Clipboard;
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}
fn open(hwnd: HWND) -> Option<Clipboard> {
    for ms in [0, 5, 10, 20, 40] {
        std::thread::sleep(Duration::from_millis(ms));
        if unsafe { OpenClipboard(hwnd) } != 0 {
            return Some(Clipboard);
        }
    }
    None
}
impl Clipboard {
    fn read(&self) -> Option<String> {
        unsafe {
            for name in [
                c"ExcludeClipboardContentFromMonitorProcessing",
                c"CanIncludeInClipboardHistory",
                c"CanUploadToCloudClipboard",
                c"Clipboard Viewer Ignore",
                c"SyClip.Private",
            ] {
                let fmt = RegisterClipboardFormatA(name.as_ptr().cast());
                if fmt == 0 || IsClipboardFormatAvailable(fmt) != 0 {
                    return None;
                }
            }
            if IsClipboardFormatAvailable(UNICODE) == 0 || IsClipboardFormatAvailable(15) != 0 {
                return None;
            }
            let h = GetClipboardData(UNICODE);
            if h.is_null() {
                return None;
            }
            let size = GlobalSize(h);
            if !(2..=transfer::LIMIT * 4 + 2).contains(&size) {
                return None;
            }
            let p = GlobalLock(h).cast::<u16>();
            if p.is_null() {
                return None;
            }
            let data = std::slice::from_raw_parts(p, size / 2);
            let text = data
                .iter()
                .position(|&v| v == 0)
                .and_then(|n| String::from_utf16(&data[..n]).ok());
            GlobalUnlock(h);
            text.map(|s| s.replace("\r\n", "\n"))
                .filter(|s| !s.is_empty() && s.len() <= transfer::LIMIT)
        }
    }
    fn write(&self, text: &str) -> Result<()> {
        let wide: Vec<u16> = text
            .replace("\r\n", "\n")
            .replace('\n', "\r\n")
            .encode_utf16()
            .chain([0])
            .collect();
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
            ensure!(!h.is_null());
            let p = GlobalLock(h);
            if p.is_null() {
                GlobalFree(h);
                bail!("GlobalLock")
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), p.cast(), wide.len());
            GlobalUnlock(h);
            if EmptyClipboard() == 0 || SetClipboardData(UNICODE, h).is_null() {
                GlobalFree(h);
                bail!("clipboard write")
            }
            let fmt = RegisterClipboardFormatA(c"SyClip.Private".as_ptr().cast());
            if fmt != 0 {
                let tag = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, 4);
                if !tag.is_null() && SetClipboardData(fmt, tag).is_null() {
                    GlobalFree(tag);
                }
            }
        }
        Ok(())
    }
}

pub(super) fn identity() -> Result<(String, String, [u8; 32], [u8; 16], Option<[u8; 32]>)> {
    let path = std::env::current_exe()?
        .parent()
        .unwrap()
        .join("sy-data/credentials.bin");
    let a: Account = toml::from_str(&String::from_utf8(protect(std::fs::read(path)?, false)?)?)?;
    Ok((a.server, a.user, a.pin, a.device, Some(a.token)))
}
pub fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let dir = std::env::current_exe()?.parent().unwrap().join("sy-data");
    let path = dir.join("credentials.bin");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    match args.as_slice() {
        [cmd, rest @ ..] if cmd == "circle" => return rt.block_on(crate::circle::manage(rest)),
        [cmd, server, user, pin] if cmd == "register" => {
            crate::circle::check_console()?;
            ensure!(!path.exists(), "Already paired");
            std::fs::create_dir_all(dir)?;
            let user = sy_proto::validate_username(user).map_err(anyhow::Error::msg)?;
            let mut fp = [0; 32];
            hex::decode_to_slice(pin.replace(':', ""), &mut fp)?;
            let device = sy_proto::random_bytes()?;
            let (token, key, uri) = rt.block_on(async {
                let (mut ws, _) = net::connect(server, fp).await?;
                net::hello(&mut ws, device).await?;
                net::send(
                    &mut ws,
                    &Frame::Register {
                        username: user.clone(),
                        device_name: "Windows".into(),
                    },
                )
                .await?;
                match net::recv(&mut ws).await? {
                    Frame::RegisterOk {
                        device_token,
                        enc_key,
                        otpauth_uri,
                        ..
                    } => Ok((device_token, enc_key, otpauth_uri)),
                    Frame::AuthFail { reason } => bail!("{reason}"),
                    _ => bail!("unexpected register reply"),
                }
            })?;
            let account = Account {
                server: server.clone(),
                user,
                pin: fp,
                device,
                token,
                key,
            };
            let bytes = protect(toml::to_string(&account)?.into_bytes(), true)?;
            std::fs::File::create_new(path)?.write_all(&bytes)?;
            return crate::circle::show_qr(&uri);
        }
        [cmd] if cmd == "--self-test" => {
            let sample = sy_proto::random_bytes::<32>()?;
            let blob = protect(sample.to_vec(), true)?;
            ensure!(protect(blob, false)? == sample);
            let mut rx = transfer::Receiver::default();
            let mut ok = false;
            for f in transfer::encode(&sample, [1; 16], "SyClip 中文🙂")? {
                if let Event::Text(s) = rx.feed(&sample, f)? {
                    ok = s == "SyClip 中文🙂";
                }
            }
            ensure!(ok);
            println!("DPAPI and encrypted text OK");
            return Ok(());
        }
        [cmd, server, user, pin] if cmd == "join" => {
            ensure!(!path.exists(), "Already paired");
            std::fs::create_dir_all(dir)?;
            let account = rt.block_on(join(server.clone(), user.clone(), pin.clone()))?;
            let bytes = protect(toml::to_string(&account)?.into_bytes(), true)?;
            std::fs::File::create_new(path)?.write_all(&bytes)?;
            println!("Paired. Run sy.exe --background to start.");
            return Ok(());
        }
        [cmd] if cmd == "--background" => (),
        _ => {
            println!(
                "sy.exe register HOST:PORT USER SHA256\nsy.exe circle status|delete|cancel [HOST:PORT USER SHA256]\nsy.exe join HOST:PORT USER SHA256\nsy.exe --background"
            );
            return Ok(());
        }
    }
    let account: Account =
        toml::from_str(&String::from_utf8(protect(std::fs::read(path)?, false)?)?)?;
    unsafe {
        use windows_sys::Win32::{System::Threading::*, UI::Shell::*};
        let mutex = CreateMutexA(null(), 0, c"Local\\SyClip.Windows".as_ptr().cast());
        ensure!(
            !mutex.is_null() && GetLastError() != ERROR_ALREADY_EXISTS,
            "Already running or mutex unavailable"
        );
        let hwnd = CreateWindowExW(
            0,
            windows_sys::w!("STATIC"),
            windows_sys::w!("SyClip"),
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        ensure!(
            !hwnd.is_null() && AddClipboardFormatListener(hwnd) != 0,
            "Clipboard listener failed"
        );
        const TRAY: u32 = WM_APP + 2;
        let mut icon = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: LoadIconW(null_mut(), IDI_APPLICATION),
            ..Default::default()
        };
        icon.szTip[..6].copy_from_slice(&"SyClip".encode_utf16().collect::<Vec<_>>());
        ensure!(Shell_NotifyIconW(NIM_ADD, &icon) != 0, "Tray unavailable");
        windows_sys::Win32::System::Console::FreeConsole();
        let (local, mut rx) = watch::channel(String::new());
        let (remote, mut incoming) = watch::channel((0, String::new()));
        let handle = hwnd as usize;
        let (stop, mut paused) = watch::channel(false);
        std::thread::spawn(move || {
            rt.block_on(async move {
                loop {
                    if *paused.borrow_and_update() {
                        if paused.changed().await.is_err() {
                            break;
                        }
                        continue;
                    }
                    tokio::select! {
                        _ = paused.changed() => continue,
                        _ = session(&account, handle, &mut rx, &remote) => {
                            PostMessageW(handle as HWND, STATUS, 0, 0);
                        }
                    }
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            })
        });
        let mut connected = false;
        let mut msg = MSG::default();
        let mut own = GetClipboardSequenceNumber();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            match msg.message {
                STATUS => connected = msg.wParam == 1 && !*stop.borrow(),
                WM_CLOSE => break,
                WM_CLIPBOARDUPDATE if !*stop.borrow() => {
                    // Let OLE producers finish flushing delayed formats before opening.
                    SetTimer(hwnd, 1, 60, None);
                }
                WM_TIMER if msg.wParam == 1 => {
                    KillTimer(hwnd, 1);
                    if *stop.borrow() {
                        continue;
                    }

                    if let Some(clip) = open(hwnd) {
                        let seq = GetClipboardSequenceNumber();
                        if seq != own {
                            if let Some(s) = clip.read() {
                                local.send_replace(s);
                            }
                            own = GetClipboardSequenceNumber();
                        }
                    }
                }
                REMOTE if !*stop.borrow() && incoming.has_changed().unwrap_or(false) => {
                    let v = incoming.borrow_and_update();
                    if let Some(clip) = open(hwnd) {
                        if v.0 == GetClipboardSequenceNumber() && clip.write(&v.1).is_ok() {
                            own = GetClipboardSequenceNumber()
                        }
                    }
                }
                TRAY if msg.lParam as u32 == WM_RBUTTONUP => {
                    let menu = CreatePopupMenu();
                    let mut pt = POINT::default();
                    GetCursorPos(&mut pt);
                    let was = *stop.borrow();
                    let status = if was {
                        windows_sys::w!("SyClip · 已暂停")
                    } else if connected {
                        windows_sys::w!("SyClip · 已连接")
                    } else {
                        windows_sys::w!("SyClip · 连接中")
                    };
                    AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, status);
                    AppendMenuW(
                        menu,
                        MF_STRING,
                        1,
                        if was {
                            windows_sys::w!("恢复同步")
                        } else {
                            windows_sys::w!("暂停同步")
                        },
                    );
                    AppendMenuW(menu, MF_STRING, 2, windows_sys::w!("退出 SyClip"));
                    SetForegroundWindow(hwnd);
                    let choice = TrackPopupMenu(
                        menu,
                        TPM_RETURNCMD | TPM_RIGHTBUTTON,
                        pt.x,
                        pt.y,
                        0,
                        hwnd,
                        null(),
                    );
                    DestroyMenu(menu);
                    if choice == 2 {
                        break;
                    }
                    if choice == 1 {
                        connected = false;
                        stop.send_replace(!was);
                        incoming.borrow_and_update();
                        own = GetClipboardSequenceNumber();
                    }
                }
                _ => {
                    DispatchMessageW(&msg);
                }
            }
        }
        Shell_NotifyIconW(NIM_DELETE, &icon);
        RemoveClipboardFormatListener(hwnd);
        DestroyWindow(hwnd);
        CloseHandle(mutex);
    }
    Ok(())
}
