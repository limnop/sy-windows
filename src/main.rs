#[cfg(all(windows, not(test)))]
mod desktop;
#[cfg(any(test, windows))]
mod net;
#[cfg(any(test, windows))]
mod transfer;

#[cfg(all(windows, not(test)))]
fn main() -> anyhow::Result<()> {
    if std::env::args_os().len() > 1 {
        use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        // The GUI binary can still use an existing terminal when launched with arguments.
        unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
    let result = desktop::run();
    if std::env::args_os().len() == 1 {
        if let Err(error) = &result {
            gui::report_error(error);
        }
    }
    result
}

#[cfg(all(not(windows), not(test)))]
fn main() {
    eprintln!("Windows only. Use ./build-win.sh to cross-compile.");
    std::process::exit(1);
}

#[cfg(all(windows, not(test)))]
mod circle;

#[cfg(all(windows, not(test)))]
mod gui;
