//! Putting text on Windows' clipboard.

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{GlobalFree, HANDLE};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::core::w;

/// How often another program may be found with the clipboard open before giving up.
const TRIES: usize = 10;

/// Puts `text` on the clipboard. `private`: Windows keeps it out of the clipboard's history and
/// of the user's other devices.
pub fn set(text: &str, private: bool) -> Result<()> {
    unsafe {
        let mut tries = 0;
        while let Err(e) = OpenClipboard(None) {
            tries += 1;
            if tries == TRIES {
                return Err(e).context("another program holds the clipboard");
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let put = (|| {
            EmptyClipboard()?;
            if private {
                let name = w!("ExcludeClipboardContentFromMonitorProcessing");
                put(RegisterClipboardFormatW(name), &[0])?;
            }
            let wide: Vec<u16> = text
                .replace("\r\n", "\n")
                .replace('\n', "\r\n")
                .encode_utf16()
                .chain([0])
                .collect();
            put(u32::from(CF_UNICODETEXT.0), &wide)
        })();
        let _ = CloseClipboard();
        put
    }
}

unsafe fn put(format: u32, data: &[u16]) -> Result<()> {
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(data))?;
        let to = GlobalLock(memory) as *mut u16;
        if to.is_null() {
            let _ = GlobalFree(Some(memory));
            bail!("no memory for the clipboard");
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), to, data.len());
        let _ = GlobalUnlock(memory);
        // The clipboard owns the memory from here on, unless it did not take it.
        if let Err(e) = SetClipboardData(format, Some(HANDLE(memory.0))) {
            let _ = GlobalFree(Some(memory));
            return Err(e).context("putting text on the clipboard");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::GetClipboardData;
    use windows::Win32::System::StationsAndDesktops::{
        CloseWindowStation, CreateWindowStationW, GetProcessWindowStation, SetProcessWindowStation,
    };

    /// In a window station of its own, which has a clipboard of its own: the user's stays.
    /// `cargo test -- --ignored text_goes_to_the_clipboard`.
    #[test]
    #[ignore = "moves the test's process to another window station: run it alone"]
    fn text_goes_to_the_clipboard() {
        unsafe {
            let own = GetProcessWindowStation().unwrap();
            let other = CreateWindowStationW(None, 0, 0x037F, None).unwrap();
            SetProcessWindowStation(other).unwrap();
            let read = std::panic::catch_unwind(|| {
                set("una línea\ny otra", true).unwrap();
                OpenClipboard(None).unwrap();
                let held = GetClipboardData(u32::from(CF_UNICODETEXT.0)).unwrap();
                let from = GlobalLock(HGLOBAL(held.0)) as *const u16;
                let len = (0..).take_while(|i| *from.add(*i) != 0).count();
                let text = String::from_utf16_lossy(std::slice::from_raw_parts(from, len));
                let _ = GlobalUnlock(HGLOBAL(held.0));
                CloseClipboard().unwrap();
                text
            });
            SetProcessWindowStation(own).unwrap();
            let _ = CloseWindowStation(other);
            assert_eq!(read.unwrap(), "una línea\r\ny otra");
        }
    }
}
