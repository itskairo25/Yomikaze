// a small log file for bug reports: errors and notable events, never page contents or logins.
// kept in %APPDATA%\Yomikaze\Logs, the oldest half is dropped once it grows past a megabyte.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_BYTES: u64 = 1_000_000;

static LOCK: Mutex<()> = Mutex::new(());

pub fn folder() -> PathBuf {
    let dir = crate::store::data_dir().join("Logs");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn file() -> PathBuf {
    folder().join("yomikaze.log")
}

fn write(level: &str, message: &str) {
    let _guard = LOCK.lock();
    let path = file();
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        // keep the newer half
        if let Ok(text) = fs::read_to_string(&path) {
            let cut = text.len() / 2;
            let start = text[cut..].find('\n').map_or(cut, |i| cut + i + 1);
            let _ = fs::write(&path, &text[start..]);
        }
    }
    let time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    let line = format!("{time} {level:<5} {}\n", message.replace('\n', " "));
    if let Ok(mut out) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = out.write_all(line.as_bytes());
    }
}

pub fn info(message: impl AsRef<str>) {
    write("INFO", message.as_ref());
}

pub fn warn(message: impl AsRef<str>) {
    write("WARN", message.as_ref());
}

pub fn error(message: impl AsRef<str>) {
    write("ERROR", message.as_ref());
}

// crashes end up in the log too
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        error(format!("crash: {info}"));
        previous(info);
    }));
}

// the log with a short header about this pc, ready to attach to a bug report
pub fn export_text() -> String {
    let log = fs::read_to_string(file()).unwrap_or_default();
    let header = format!(
        "Yomikaze {} for Windows\nOS: {} {}\nExported: {}\n\n",
        crate::app::VERSION_LABEL,
        std::env::consts::OS,
        std::env::consts::ARCH,
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
    );
    if log.is_empty() { format!("{header}(the log is empty)\n") } else { header + &log }
}

pub fn clear() {
    let _guard = LOCK.lock();
    let _ = fs::remove_file(file());
}

pub fn size() -> u64 {
    fs::metadata(file()).map(|m| m.len()).unwrap_or(0)
}
