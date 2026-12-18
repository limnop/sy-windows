#[cfg(all(windows, not(test)))]
mod desktop;
#[cfg(any(test, windows))]
mod net;
#[cfg(any(test, windows))]
mod transfer;

#[cfg(all(windows, not(test)))]
fn main() -> anyhow::Result<()> {
    desktop::run()
}

#[cfg(all(not(windows), not(test)))]
fn main() {
    eprintln!("Windows only. Use ./build-win.sh to cross-compile.");
    std::process::exit(1);
}

#[cfg(all(windows, not(test)))]
mod circle;
