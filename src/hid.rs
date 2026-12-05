//! Транспорт: поиск донгла и обмен пакетами по hidraw.
//!
//! Протокол Compx взят из веб-драйвера ATK V HUB (hub.atk.pro), справочник — `ref/PROTOCOL.md`.
//! Output report 8, 16 байт после Report ID:
//!   [0] команда  [1] статус  [2..3] адрес EEPROM (big-endian)  [4] длина данных
//!   [5..14] данные  [15] checksum = 0x55 - (8 + sum(байты 0..14))
//! Ответ приходит input report 8 с тем же кодом команды.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const VENDOR_ID: u32 = 0x3554;
const REPORT_ID: u8 = 8;
const TIMEOUT: Duration = Duration::from_millis(500);
const RETRIES: usize = 3;
/// Сколько байт данных влезает в один пакет.
pub const CHUNK: usize = 10;

pub mod cmd {
    pub const ONLINE: u8 = 0x03;
    pub const BATTERY: u8 = 0x04;
    pub const SET_EEPROM: u8 = 0x07;
    pub const GET_EEPROM: u8 = 0x08;
    pub const CIDMID: u8 = 0x10;
    pub const MOUSE_VERSION: u8 = 0x12;
    pub const DONGLE_VERSION: u8 = 0x1D;
}

#[derive(Debug)]
pub enum Error {
    NotFound,
    NoAccess(PathBuf),
    Asleep,
    Timeout(u8),
    Rejected { addr: u16, status: u8 },
    Io(io::Error),
    Invalid(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let msg = match self {
            Error::NotFound => tr!("VXE dongle not found. Is it plugged in?", "Донгл VXE не найден. Он воткнут?"),
            Error::NoAccess(p) => tr!(
                "No access to {}. The udev rule is missing (see README).",
                "Нет доступа к {}. Нужно udev-правило (см. README).",
                p.display()
            ),
            Error::Asleep => tr!(
                "The dongle is there, but the mouse doesn't answer: asleep or out of battery",
                "Донгл на связи, но мышь не отвечает: спит или села"
            ),
            Error::Timeout(c) => tr!(
                "The mouse did not answer command 0x{c:02x} (asleep or out of battery?)",
                "Мышь не ответила на команду 0x{c:02x} (спит или села?)"
            ),
            Error::Rejected { addr, status } => tr!(
                "The mouse rejected a write at address {addr} (status {status})",
                "Мышь отклонила запись по адресу {addr} (статус {status})"
            ),
            Error::Io(e) => tr!("I/O error: {e}", "Ошибка ввода-вывода: {e}"),
            Error::Invalid(msg) => msg.clone(),
        };
        f.write_str(&msg)
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Контрольный байт Compx: 0x55 минус сумма.
pub fn crc(values: &[u8]) -> u8 {
    values.iter().fold(0x55u8, |acc, &v| acc.wrapping_sub(v))
}

/// Донгл и интерфейс, через который с ним говорить.
pub struct Found {
    pub path: PathBuf,
    /// Имя донгла из USB, например «Compx VXE NordicMouse 1K Dongle».
    pub name: String,
}

/// Ищет интерфейс донгла, в дескрипторе которого есть Report ID 8 (`0x85 0x08`).
pub fn find_device() -> Option<Found> {
    let mut nodes: Vec<PathBuf> = fs::read_dir("/sys/class/hidraw").ok()?.flatten().map(|e| e.path()).collect();
    nodes.sort();
    for node in nodes {
        let (Ok(uevent), Ok(desc)) =
            (fs::read_to_string(node.join("device/uevent")), fs::read(node.join("device/report_descriptor")))
        else {
            continue;
        };
        let Some((vendor, _)) = parse_hid_id(&uevent) else { continue };
        if vendor == VENDOR_ID && desc.windows(2).any(|w| w == [0x85, REPORT_ID]) {
            let name = uevent.lines().find_map(|l| l.strip_prefix("HID_NAME=")).unwrap_or("").to_string();
            return Some(Found { path: Path::new("/dev").join(node.file_name()?), name });
        }
    }
    None
}

/// `HID_ID=0003:00003554:0000F58A` → (vendor, product).
fn parse_hid_id(uevent: &str) -> Option<(u32, u32)> {
    let id = uevent.lines().find_map(|l| l.strip_prefix("HID_ID="))?;
    let mut parts = id.split(':').skip(1).map(|v| u32::from_str_radix(v, 16).ok());
    Some((parts.next()??, parts.next()??))
}

pub struct Response([u8; 16]);

impl Response {
    pub fn status(&self) -> u8 {
        self.0[1]
    }
    /// Десять байт данных после заголовка.
    pub fn data(&self) -> &[u8] {
        &self.0[5..15]
    }
}

pub struct Device {
    file: File,
    pub path: PathBuf,
    pub name: String,
}

impl Device {
    pub fn open(path: Option<&Path>) -> Result<Self> {
        let found = match path {
            Some(p) => Found { path: p.to_path_buf(), name: String::new() },
            None => find_device().ok_or(Error::NotFound)?,
        };
        let file = OpenOptions::new().read(true).write(true).open(&found.path).map_err(|e| match e.kind() {
            io::ErrorKind::PermissionDenied => Error::NoAccess(found.path.clone()),
            io::ErrorKind::NotFound => Error::NotFound,
            _ => Error::Io(e),
        })?;
        Ok(Device { file, path: found.path, name: found.name })
    }

    fn wait_readable(&self, timeout: Duration) -> bool {
        let mut pfd = libc::pollfd { fd: self.file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: один pollfd на открытый дескриптор, время ожидания конечное.
        unsafe { libc::poll(&mut pfd, 1, timeout.as_millis() as i32) > 0 }
    }

    /// Отправляет команду и ждёт ответ с тем же кодом (и тем же адресом — для EEPROM).
    /// Ядро (драйвер hid-kysona) тоже шлёт свои запросы батареи, поэтому чужие ответы пропускаем.
    pub fn xfer(&mut self, command: u8, addr: u16, len: u8, data: &[u8]) -> Result<Response> {
        let mut pkt = [0u8; 17];
        pkt[0] = REPORT_ID;
        pkt[1] = command;
        pkt[3..5].copy_from_slice(&addr.to_be_bytes());
        pkt[5] = len;
        pkt[6..6 + data.len()].copy_from_slice(data);
        pkt[16] = crc(&pkt[..16]);

        let check_addr = matches!(command, cmd::GET_EEPROM | cmd::SET_EEPROM);
        let mut buf = [0u8; 64];
        for _ in 0..RETRIES {
            self.file.write_all(&pkt)?;
            let deadline = Instant::now() + TIMEOUT;
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                if !self.wait_readable(left.min(Duration::from_millis(100))) {
                    continue;
                }
                let n = self.file.read(&mut buf)?;
                let same_addr = !check_addr || buf[3..5] == pkt[3..5];
                if n >= 17 && buf[0] == REPORT_ID && buf[1] == command && same_addr {
                    let mut resp = [0u8; 16];
                    resp.copy_from_slice(&buf[1..17]);
                    return Ok(Response(resp));
                }
            }
        }
        Err(Error::Timeout(command))
    }

    /// Читает `len` байт EEPROM кусками по 10.
    pub fn read_eeprom(&mut self, addr: u16, len: usize) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(len);
        while out.len() < len {
            let n = (len - out.len()).min(CHUNK);
            let at = addr + out.len() as u16;
            let r = self.xfer(cmd::GET_EEPROM, at, n as u8, &[])?;
            if r.status() != 0 {
                return Err(Error::Rejected { addr: at, status: r.status() });
            }
            out.extend_from_slice(&r.data()[..n]);
        }
        Ok(out)
    }

    /// Пишет до 10 байт одним пакетом — так же, как пишет веб-драйвер.
    pub fn write_eeprom(&mut self, addr: u16, data: &[u8]) -> Result<()> {
        assert!(data.len() <= CHUNK, "a packet holds at most {CHUNK} bytes");
        let r = self.xfer(cmd::SET_EEPROM, addr, data.len() as u8, data)?;
        match r.status() {
            0 => Ok(()),
            status => Err(Error::Rejected { addr, status }),
        }
    }

    pub fn online(&mut self) -> Result<bool> {
        Ok(self.xfer(cmd::ONLINE, 0, 0, &[])?.data()[0] == 1)
    }

    /// Ошибка `Asleep`, если мышь не на связи — чтобы не ждать таймаутов на каждой команде.
    pub fn require_online(&mut self) -> Result<()> {
        if self.online()? { Ok(()) } else { Err(Error::Asleep) }
    }

    pub fn battery(&mut self) -> Result<Battery> {
        let r = self.xfer(cmd::BATTERY, 0, 0, &[])?;
        let d = r.data();
        Ok(Battery { level: d[0].min(100), charging: d[1] != 0, millivolts: u16::from_be_bytes([d[2], d[3]]) })
    }

    pub fn info(&mut self) -> Result<Info> {
        let m = self.xfer(cmd::MOUSE_VERSION, 0, 0, &[])?;
        let d = self.xfer(cmd::DONGLE_VERSION, 0, 0, &[])?;
        let c = self.xfer(cmd::CIDMID, 0, 0, &[])?;
        let ver = |r: &Response| format!("{:x}.{:02x}", r.data()[0], r.data()[1]);
        Ok(Info {
            mouse_fw: ver(&m),
            // не все донглы отдают версию — тогда в ответе ненулевой статус
            dongle_fw: (d.status() == 0).then(|| ver(&d)),
            cid: c.data()[0],
            mid: c.data()[1],
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Battery {
    pub level: u8,
    pub charging: bool,
    pub millivolts: u16,
}

#[derive(Clone, Debug)]
pub struct Info {
    pub mouse_fw: String,
    pub dongle_fw: Option<String>,
    pub cid: u8,
    pub mid: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_matches_real_response() {
        // ответ мыши на GetBatteryLevel, снятый с R1 PRO MAX
        let resp = [8, 0x04, 0, 0, 0, 0x02, 0x0f, 0, 0x0d, 0xf6, 0, 0, 0, 0, 0, 0];
        assert_eq!(crc(&resp), 0x35);
    }

    #[test]
    fn hid_id_parses() {
        let u = "DRIVER=kysona\nHID_ID=0003:00003554:0000F58A\nHID_NAME=Compx";
        assert_eq!(parse_hid_id(u), Some((0x3554, 0xF58A)));
    }
}
