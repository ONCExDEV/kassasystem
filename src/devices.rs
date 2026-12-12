//! Receipt printer, cash drawer and customer display.
use crate::db::Res;
use crate::format::amount;
use crate::i18n::{tr, trf};
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Installed Windows printers; the flag marks the default one.
pub fn printers() -> Vec<(String, bool)> {
    use windows_sys::Win32::Graphics::Printing::*;
    unsafe {
        let mut default = [0u16; 512];
        let mut len = default.len() as u32;
        let default = if GetDefaultPrinterW(default.as_mut_ptr(), &mut len) != 0 {
            String::from_utf16_lossy(&default[..(len as usize).saturating_sub(1)])
        } else {
            String::new()
        };
        let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
        let (mut needed, mut count) = (0u32, 0u32);
        EnumPrintersW(flags, std::ptr::null(), 4, std::ptr::null_mut(), 0, &mut needed, &mut count);
        if needed == 0 {
            return vec![];
        }
        // u64 elements: the structures need 8 byte alignment.
        let mut buf = vec![0u64; needed as usize / 8 + 1];
        if EnumPrintersW(flags, std::ptr::null(), 4, buf.as_mut_ptr().cast(), needed, &mut needed, &mut count) == 0 {
            return vec![];
        }
        std::slice::from_raw_parts(buf.as_ptr().cast::<PRINTER_INFO_4W>(), count as usize)
            .iter()
            .map(|p| {
                let mut n = 0;
                while *p.pPrinterName.add(n) != 0 {
                    n += 1;
                }
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(p.pPrinterName, n));
                let is_default = name == default;
                (name, is_default)
            })
            .collect()
    }
}

/// Sends bytes to the printer without any conversion by Windows.
pub fn print_raw(printer: &str, data: &[u8]) -> Res<()> {
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Graphics::Printing::*;
    if printer.is_empty() {
        return Err(tr("Choose a printer in Settings first"));
    }
    let fail = |code: u32| {
        trf("Printing failed (Windows error {0}). Check that printer '{1}' is available.", &[&code.to_string(), printer])
    };
    unsafe {
        let mut handle = std::mem::zeroed();
        if OpenPrinterW(wide(printer).as_ptr(), &mut handle, std::ptr::null()) == 0 {
            return Err(fail(GetLastError()));
        }
        let (mut name, mut kind) = (wide("KASSA"), wide("RAW"));
        let info = DOC_INFO_1W { pDocName: name.as_mut_ptr(), pOutputFile: std::ptr::null_mut(), pDatatype: kind.as_mut_ptr() };
        let mut result = Ok(());
        if StartDocPrinterW(handle, 1, &info) == 0 {
            result = Err(fail(GetLastError()));
        } else {
            let mut written = 0;
            if StartPagePrinter(handle) == 0
                || WritePrinter(handle, data.as_ptr().cast(), data.len() as u32, &mut written) == 0
                || written as usize != data.len()
            {
                result = Err(fail(GetLastError()));
            }
            EndPagePrinter(handle);
            EndDocPrinter(handle);
        }
        ClosePrinter(handle);
        result
    }
}

pub fn serial_ports() -> Vec<String> {
    let mut ports: Vec<String> = serialport::available_ports().unwrap_or_default().into_iter().map(|p| p.port_name).collect();
    ports.sort_by_key(|p| (p.len(), p.clone()));
    ports.dedup();
    ports
}

/// Upper half of code page 437, which these displays use.
const CP437: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»";

fn display_bytes(text: &str) -> Vec<u8> {
    text.chars()
        .take(20)
        .flat_map(|c| match CP437.chars().position(|x| x == c) {
            _ if (' '..='~').contains(&c) => vec![c as u8],
            Some(i) => vec![0x80 + i as u8],
            None => crate::format::ascii(&c.to_string()).into_bytes(),
        })
        .take(20)
        .collect()
}

/// Two lines of 20 characters, CD5220 protocol.
fn display_write(port: &str, baud: u32, line1: &str, line2: &str) -> Res<()> {
    if port.is_empty() {
        return Err(tr("Choose a COM port first"));
    }
    let run = || -> Result<(), String> {
        let mut p = serialport::new(port, baud).timeout(Duration::from_secs(2)).open().map_err(|e| e.to_string())?;
        p.write_all(&[0x0C]).map_err(|e| e.to_string())?; // clear
        std::thread::sleep(Duration::from_millis(20));
        p.write_all(&display_bytes(line1)).map_err(|e| e.to_string())?;
        p.write_all(&[0x1B, 0x51, 0x02]).map_err(|e| e.to_string())?; // line 2
        std::thread::sleep(Duration::from_millis(20));
        p.write_all(&display_bytes(line2)).map_err(|e| e.to_string())?;
        p.flush().map_err(|e| e.to_string())
    };
    run().map_err(|e| trf("Customer display error: {0}", &[&e]))
}

struct DisplayJob {
    port: String,
    baud: u32,
    lines: [String; 2],
    done: Option<Box<dyn FnOnce(Res<()>) + Send>>,
}

/// Writes in the background so a slow or missing display never blocks a sale.
#[derive(Clone)]
pub struct Display(Sender<DisplayJob>);

impl Default for Display {
    fn default() -> Self {
        let (tx, rx) = channel::<DisplayJob>();
        std::thread::spawn(move || {
            while let Ok(mut job) = rx.recv() {
                // Only the latest cart matters when several are waiting.
                while job.done.is_none() {
                    match rx.try_recv() {
                        Ok(newer) => job = newer,
                        Err(_) => break,
                    }
                }
                let r = display_write(&job.port, job.baud, &job.lines[0], &job.lines[1]);
                if let Some(done) = job.done {
                    done(r);
                }
            }
        });
        Display(tx)
    }
}

impl Display {
    fn send(&self, port: &str, baud: u32, lines: [String; 2], done: Option<Box<dyn FnOnce(Res<()>) + Send>>) {
        let _ = self.0.send(DisplayJob { port: port.into(), baud, lines, done });
    }

    /// Last added product on line 1, running total on line 2.
    pub fn cart(&self, port: &str, baud: u32, last: Option<&str>, total: f64) {
        if !port.is_empty() {
            let lines = match last {
                Some(name) => [name.to_string(), total_line(total)],
                None => [tr("Welcome!"), String::new()],
            };
            self.send(port, baud, lines, None);
        }
    }

    pub fn thank_you(&self, port: &str, baud: u32, total: f64) {
        if !port.is_empty() {
            self.send(port, baud, [tr("Thank you!"), total_line(total)], None);
        }
    }

    pub fn test(&self, port: &str, baud: u32, done: impl FnOnce(Res<()>) + Send + 'static) {
        self.send(port, baud, [tr("Test message"), "KASSA".into()], Some(Box::new(done)));
    }
}

fn total_line(total: f64) -> String {
    format!("{} EUR {}", tr("Total"), amount(total))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn display_text_is_at_most_20_bytes() {
        assert_eq!(display_bytes("Café"), b"Caf\x82");
        assert_eq!(display_bytes("A name that is much too long €").len(), 20);
    }
    #[test]
    fn missing_printer_gives_an_error() {
        assert!(print_raw("", b"x").is_err());
        assert!(print_raw("No such printer 123", b"x").is_err());
        printers();
        serial_ports();
    }
}
