//! JK-PB firmware flasher core. NOT verified on a device yet.
//!
//! Protocol (as implemented by the vendor updater JK-BMS-MONITOR 3.11 and 2.7.0.22;
//! described in https://github.com/thebitrock/jkbms/blob/main/docs/firmware-update.md):
//!   1. Modbus FC10 write of 0x0000 to 0x1626 (1 register) -> device enters the bootloader.
//!   2. image[..len-12] as checksum XMODEM: SOH n ~n 128 B (0xFF pad) sum8; last block + 04 04 04;
//!      driven by bootloader ACK 06 (next / done), NAK 15 (resend previous), CAN 18 (abort).
//! Source of truth: the vendor updater (3.11 and 2.7.0.22). Nothing here is verified on a device.

use std::io::{self, Write};
use std::time::{Duration, Instant};

pub use serialport::SerialPort;

pub const ACK: u8 = 0x06;
pub const NAK: u8 = 0x15;
pub const CAN: u8 = 0x18;
pub const EOT: u8 = 0x04;
pub const SOH: u8 = 0x01;
/// Flash address the application image is linked for (all V15 and V19 PB images).
pub const APP_BASE: u32 = 0x0800_2000;
const FW_KEY: &[u8; 32] = b"A39FF3F613F94FDD957EC22EF642ADA9";

pub fn crc16(b: &[u8]) -> u16 {
    let mut c: u16 = 0xFFFF;
    for &x in b {
        c ^= x as u16;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xA001 } else { c >> 1 };
        }
    }
    c
}

pub fn modbus(slave: u8, pdu: &[u8]) -> Vec<u8> {
    let mut f = vec![slave];
    f.extend_from_slice(pdu);
    let c = crc16(&f);
    f.extend_from_slice(&c.to_le_bytes());
    f
}

/// FC10, register 0x1626, 1 register, value 0.
pub fn enter_frame(slave: u8) -> Vec<u8> {
    modbus(slave, &[0x10, 0x16, 0x26, 0x00, 0x01, 0x02, 0x00, 0x00])
}

// ---------------------------------------------------------------- XMODEM

#[derive(Debug, PartialEq)]
pub enum Act {
    Send(Vec<u8>),
    Done,
    Fail(String),
    Wait,
}

/// Mirror of the vendor sender (updater 3.11 and 2.7.0.22).
pub struct Xmodem<'a> {
    body: &'a [u8],
    pub n: usize,
    pub sent: usize,
}

impl<'a> Xmodem<'a> {
    pub fn new(body: &'a [u8]) -> Self {
        Xmodem { body, n: body.len().div_ceil(128), sent: 0 }
    }

    pub fn block(&self, i: usize) -> Vec<u8> {
        let mut d = self.body[i * 128..((i + 1) * 128).min(self.body.len())].to_vec();
        d.resize(128, 0xFF);
        let num = ((i + 1) & 0xFF) as u8;
        let sum = d.iter().fold(0u8, |a, &x| a.wrapping_add(x));
        let mut b = vec![SOH, num, !num];
        b.extend_from_slice(&d);
        b.push(sum);
        if i == self.n - 1 {
            b.extend_from_slice(&[EOT; 3]);
        }
        b
    }

    fn send_next(&mut self) -> Act {
        let b = self.block(self.sent);
        self.sent += 1;
        Act::Send(b)
    }

    /// The newest ACK/NAK/CAN in the chunk wins; every other byte (0x00 too) is skipped.
    /// Same scan as the vendor updater 3.11 and 2.7.0.22.
    pub fn on_rx(&mut self, chunk: &[u8]) -> Act {
        for &c in chunk.iter().rev() {
            match c {
                ACK if self.sent == self.n => return Act::Done,
                ACK => return self.send_next(),
                NAK => {
                    self.sent = self.sent.saturating_sub(1);
                    return self.send_next();
                }
                CAN => return Act::Fail("bootloader sent CAN".into()),
                _ => {}
            }
        }
        Act::Wait
    }
}

// ---------------------------------------------------------------- image

#[derive(Debug)]
pub struct Image {
    pub data: Vec<u8>,
    pub version: String,
    pub model: String,
    pub built_ms: i64,
    pub validity_h: i32,
    /// Some("JK-PB2A16S20P V19.36") when the decrypted image is byte-identical to an official file.
    pub known: Option<&'static str>,
}

/// sha256 of the 17 official decrypted images (jkbms.net mirror 2026-11-30: V15.42, V19.31, V19.36).
/// An image outside this list may be corrupt or modified: flashing it needs `Overrides::unknown_image`.
const KNOWN_IMAGES: &[(&str, &str)] = &[
    ("11f94235fa4ead05596aa5884ee89995d0e2ca96f033eae67dfb1e22d78d6bc3", "JK_PB1A16S10P V15.42"),
    ("935a1c66dd63d0557751889e707bc8041f9c7910694be0e6417a61584238f7b1", "JK_PB1A16S15P V15.42"),
    ("a6d1aaa198dfbcef265768343a8dd93d33e4b9830133b37dc55769de48ef8c2d", "JK_PB2A16S15P V15.42"),
    ("b046097de583286e969b671d0264fbec420d21da1245ff7758fd9dd55a16d3d5", "JK_PB2A16S20P V15.42"),
    ("1298759a57a743d190dedd9abaf1c48f0fe44ea2ec558bf460d053c3f7bcc299", "JK-PB1A16S10P V19.31"),
    ("9360465f5583fe6b3f86341cb971f186ddf7028a83e0d1226bc9af803254e1e5", "JK-PB1A16S15P V19.31"),
    ("8b5323c052f1d9353c6dd8003d186512ad6d1aca6a3ee80c57caf568c725fe7f", "JK-PB2A16S15P V19.31"),
    ("0d699ff84c928c8508476f2a58bcad2a54dfd2afc24a4e7a42977921dcc6a776", "JK-PB2A16S20P V19.31"),
    ("6fe767de64bd60cd906042180d447038dae9ce28ece8605fff73008747953b74", "JK-PB2A16S30P V19.31"),
    ("28e977da7e3d1077333b1f226451adb34f707d7fcebd1da60bcc7daa1649f908", "JK-PB2A16S10P V19.31"),
    ("d6a07909cc996fe68e872e2e9952e16886087c33c57f2bbf1f5d2e82ff50d048", "JK-PB1A16S10P V19.36"),
    ("609b66aaa03af7ac09fc43193138a9225db20c3a38c5e4be222db21926847048", "JK-PB1A16S15P V19.36"),
    ("59031b95162964f71802190bf320e7b030989116c8dd069c53d62e98ff28cb38", "JK-PB1A16S20P V19.36"),
    ("8ba8314293e43e35fceb17cc8ef95261a7664911ef6cf8cef39217d3c166f309", "JK-PB2A16S15P V19.36"),
    ("b3936cd80390425dae5b7144c499a23fe1147c8f7666d29d132df3c172569a4b", "JK-PB2A16S20P V19.36"),
    ("814bd24b14c7359b70db397fe6804cbbf812800bef6f0da217c0f3cc70820c7f", "JK-PB2A16S30P V19.36"),
    ("066ddd2811af1ee5146e3aad3420e08eb87a0f781368be1268bfdf072bae7a5f", "JK-PB2A16S10P V19.36"),
];

pub fn sha256_hex(d: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(d).iter().map(|b| format!("{b:02x}")).collect()
}

impl Image {
    /// Load a decrypted .bin or an encrypted .jkbms and validate it (see `parse`).
    pub fn load(path: &str) -> Result<Image, String> {
        let raw = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        let data = if path.to_ascii_lowercase().ends_with(".jkbms") { decrypt(&raw)? } else { raw };
        Image::parse(data, now_ms())
    }

    pub fn parse(data: Vec<u8>, now_ms: i64) -> Result<Image, String> {
        if data.len() < 0x260 + 12 {
            return Err("image too small (< 0x26C bytes)".into());
        }
        let cstr = |o: usize| {
            let s = &data[o..o + 16];
            let s = &s[..s.iter().position(|&b| b == 0).unwrap_or(16)];
            String::from_utf8_lossy(s).into_owned()
        };
        let (version, model) = (cstr(0x200), cstr(0x250));
        if split_ver(&version).is_none() {
            return Err(format!("software version is invalid ({version:?}), expected major.minor"));
        }
        if model.is_empty() || !model.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(format!("model string is invalid ({model:?})"));
        }
        // Cortex-M vector table: initial SP in SRAM, Thumb reset handler inside this image.
        let u32_at = |o: usize| u32::from_le_bytes(data[o..o + 4].try_into().unwrap());
        let (sp, reset) = (u32_at(0), u32_at(4));
        let end = APP_BASE + data.len() as u32;
        if !(0x2000_0000..=0x2002_0000).contains(&sp) || sp % 4 != 0 {
            return Err(format!("initial SP {sp:#010x} is not in SRAM: not a PB application image"));
        }
        if reset & 1 == 0 || !(APP_BASE..end).contains(&(reset & !1)) {
            return Err(format!("reset vector {reset:#010x} is outside the image at {APP_BASE:#010x}"));
        }
        let t = data.len() - 12;
        let built_ms = i64::from_le_bytes(data[t..t + 8].try_into().unwrap());
        let validity_h = i32::from_le_bytes(data[t + 8..t + 12].try_into().unwrap());
        let code = u32_at(0x260);
        if !(1..=999).contains(&code) {
            return Err(format!("model code {code:#x} at 0x260 is not plausible: not a PB application image"));
        }
        if expired(built_ms, validity_h, now_ms) {
            return Err(format!("image expired: built {built_ms} ms, valid {validity_h} h (the vendor tool refuses it too)"));
        }
        let h = sha256_hex(&data);
        let known = KNOWN_IMAGES.iter().find(|(k, _)| *k == h).map(|(_, v)| *v);
        Ok(Image { data, version, model, built_ms, validity_h, known })
    }

    /// What goes on the wire: the image without its 12-byte trailer.
    pub fn body(&self) -> &[u8] {
        &self.data[..self.data.len() - 12]
    }
}

/// .jkbms = AES-256-CBC (zero IV, PKCS7) of [u32 LE size][zlib stream].
pub fn decrypt(raw: &[u8]) -> Result<Vec<u8>, String> {
    use aes::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};
    use std::io::Read;
    let pt = cbc::Decryptor::<aes::Aes256>::new(FW_KEY.into(), &[0u8; 16].into())
        .decrypt_padded_vec::<Pkcs7>(raw)
        .map_err(|_| "decryption failed: not a PB .jkbms firmware file".to_string())?;
    if pt.len() < 4 {
        return Err("decrypted payload too short".into());
    }
    const MAX: usize = 4 << 20; // real images are ~100 KB
    let size = u32::from_le_bytes(pt[..4].try_into().unwrap()) as usize;
    if size > MAX {
        return Err(format!("size field {size} is not plausible for a PB image"));
    }
    let mut out = Vec::with_capacity(size);
    flate2::read::ZlibDecoder::new(&pt[4..])
        .take(MAX as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("inflate failed: {e}"))?;
    if out.len() != size {
        return Err(format!("size mismatch: header {size}, inflated {}", out.len()));
    }
    Ok(out)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Vendor rule (JK-BMS-MONITOR 3.11): hours > 0 limits the image to [built-2 h, built+hours].
pub fn expired(built_ms: i64, hours: i32, now_ms: i64) -> bool {
    hours > 0 && (now_ms > built_ms + hours as i64 * 3_600_000 || now_ms < built_ms - 7_200_000)
}

/// "19.36" -> (19, 36). The vendor requires exactly two dot-separated numbers.
pub fn split_ver(v: &str) -> Option<(u32, u32)> {
    let (a, b) = v.split_once('.')?;
    if a.is_empty() || b.is_empty() || !(a.bytes().chain(b.bytes())).all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((a.parse().ok()?, b.parse().ok()?))
}

/// What the running application reports (0x1400 model, 0x1410 hardware, 0x1418 firmware).
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub model: String,
    pub hw: String,
    pub fw: String,
}

#[derive(Debug, PartialEq)]
pub enum Check {
    Ok,
    /// Same or older minor: the vendor tool refuses; allowed only with `Overrides::downgrade`.
    Downgrade(String),
    /// Wrong board for this image. No override exists: flashing it would brick the board.
    Refuse(String),
}

/// Vendor compatibility rule plus a hardware cross-check.
pub fn check_device(dev: &Device, img: &Image) -> Check {
    if dev.model != img.model {
        return Check::Refuse(format!("model mismatch (device {}, image {})", dev.model, img.model));
    }
    let Some((dm, dn)) = split_ver(&dev.fw) else { return Check::Refuse(format!("device firmware {:?} is not major.minor", dev.fw)) };
    let Some((im, inn)) = split_ver(&img.version) else { return Check::Refuse("image version is invalid".into()) };
    if dm != im {
        return Check::Refuse(format!("major version differs (device {dm}, image {im}): different hardware generation"));
    }
    let hw: String = dev.hw.chars().take_while(|c| c.is_ascii_digit()).collect();
    if let Ok(h) = hw.parse::<u32>() {
        if h != im {
            return Check::Refuse(format!("hardware version {} does not match image major {im}", dev.hw));
        }
    }
    if inn <= dn {
        return Check::Downgrade(format!("image V{} is not newer than the device V{}", img.version, dev.fw));
    }
    Check::Ok
}

/// Explicit, narrow exceptions. None of them can bypass a model or hardware mismatch.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Overrides {
    /// The application does not answer (board already in the bootloader, or address/protocol wrong).
    /// The model cannot be checked: the user must match the board's label.
    pub no_answer: bool,
    /// Re-flash the same version or go back to an older one.
    pub downgrade: bool,
    /// The image is not one of the official files (sha256 not in the list).
    pub unknown_image: bool,
}

// ---------------------------------------------------------------- serial

pub struct PortInfo {
    pub name: String,
    pub label: String,
    /// FTDI FT2232 (0403:6010) channel A = the RS485 adapter.
    pub adapter: bool,
}

pub fn ports() -> Vec<PortInfo> {
    let mut v: Vec<PortInfo> = serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| !p.port_name.starts_with("/dev/tty.")) // macOS: use the /dev/cu.* twin
        .filter(|p| !matches!(p.port_type, serialport::SerialPortType::Unknown)) // legacy ttyS* etc.
        .map(|p| {
            let (label, adapter) = match &p.port_type {
                serialport::SerialPortType::UsbPort(u) => {
                    let sn = u.serial_number.clone().unwrap_or_default();
                    // Linux/macOS report the interface number; Windows appends the channel letter to the serial.
                    let chan_a = u.interface == Some(0) || (u.interface.is_none() && sn.ends_with('A'));
                    (
                        format!("USB {:04x}:{:04x} if{} {} {}", u.vid, u.pid,
                            u.interface.map_or("?".into(), |i| i.to_string()), u.product.clone().unwrap_or_default(), sn),
                        u.vid == 0x0403 && u.pid == 0x6010 && chan_a,
                    )
                }
                t => (format!("{t:?}"), false),
            };
            PortInfo { name: p.port_name, label, adapter }
        })
        .collect();
    v.sort_by_key(|p| (!p.adapter, p.name.clone()));
    v
}

/// The one connected RS485 adapter. Refuses zero or several: never guess a port.
pub fn default_port() -> Result<String, String> {
    let a: Vec<_> = ports().into_iter().filter(|p| p.adapter).collect();
    match a.len() {
        1 => Ok(a[0].name.clone()),
        0 => Err("RS485 adapter (FTDI FT2232, channel A) is not connected; pass --port to use another device".into()),
        _ => Err(format!("{} FTDI FT2232 adapters found; pass --port explicitly", a.len())),
    }
}

pub fn open(name: &str) -> io::Result<Box<dyn SerialPort>> {
    serialport::new(name, 115_200)
        .data_bits(serialport::DataBits::Eight)
        .parity(serialport::Parity::None)
        .stop_bits(serialport::StopBits::One)
        .flow_control(serialport::FlowControl::None)
        .timeout(Duration::from_millis(250))
        .open()
        .map_err(io::Error::from)
}

/// Wait up to `timeout` for data, then collect the rest of the burst. Empty = timeout.
pub fn read_some(p: &mut dyn SerialPort, timeout: Duration) -> io::Result<Vec<u8>> {
    let mut buf = [0u8; 4096];
    p.set_timeout(timeout.max(Duration::from_millis(1)))?;
    let mut out = match p.read(&mut buf) {
        Ok(n) => buf[..n].to_vec(),
        Err(e) if e.kind() == io::ErrorKind::TimedOut => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    std::thread::sleep(Duration::from_millis(5)); // let the rest of a burst arrive
    while p.bytes_to_read()? > 0 {
        let n = p.read(&mut buf)?;
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

/// FC03 read of `n` registers at byte address `addr`, up to 3 attempts. None = no valid answer.
pub fn read_regs(p: &mut dyn SerialPort, slave: u8, addr: u16, n: u16) -> io::Result<Option<Vec<u8>>> {
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(300));
        }
        if let Some(d) = read_regs_once(p, slave, addr, n)? {
            return Ok(Some(d));
        }
    }
    Ok(None)
}

fn read_regs_once(p: &mut dyn SerialPort, slave: u8, addr: u16, n: u16) -> io::Result<Option<Vec<u8>>> {
    std::thread::sleep(Duration::from_millis(30)); // the BMS drops requests sent right after its own reply
    p.clear(serialport::ClearBuffer::Input)?;
    let mut pdu = vec![3];
    pdu.extend_from_slice(&addr.to_be_bytes());
    pdu.extend_from_slice(&n.to_be_bytes());
    p.write_all(&modbus(slave, &pdu))?;
    p.flush()?;
    let want = 5 + 2 * n as usize;
    let (mut buf, end) = (Vec::new(), Instant::now() + Duration::from_secs(1));
    while buf.len() < want && Instant::now() < end {
        buf.extend(read_some(p, end.saturating_duration_since(Instant::now()))?);
    }
    if buf.len() < want || buf[..3] != [slave, 3, 2 * n as u8] || crc16(&buf[..want - 2]).to_le_bytes() != buf[want - 2..want] {
        return Ok(None);
    }
    Ok(Some(buf[3..want - 2].to_vec()))
}

fn parse_device(d: &[u8]) -> Device {
    let cstr = |s: &[u8]| String::from_utf8_lossy(&s[..s.iter().position(|&b| b == 0).unwrap_or(s.len())]).into_owned();
    Device { model: cstr(&d[0..16]), hw: cstr(&d[16..24]), fw: cstr(&d[24..32]) }
}

/// Model, hardware and firmware version from 0x1400..0x141F (up to 3 attempts).
/// Stops before the passcode fields: never read further.
pub fn probe(p: &mut dyn SerialPort, slave: u8) -> io::Result<Option<Device>> {
    Ok(read_regs(p, slave, 0x1400, 16)?.map(|d| parse_device(&d)))
}

/// Pack current in mA (0x1298, s32, + = charge).
pub fn read_current(p: &mut dyn SerialPort, slave: u8) -> io::Result<Option<i32>> {
    Ok(read_regs(p, slave, 0x1298, 2)?.map(|d| i32::from_be_bytes([d[0], d[1], d[2], d[3]])))
}

/// Above this the pack is loaded or charging: the BMS will not protect it in the bootloader.
pub const MAX_IDLE_CURRENT_MA: i32 = 500;

/// Settings 0x1000..0x111F and extended settings 0x14B0..0x1523 as (byte address, word).
/// The update resets them to defaults. 0x1420..0x14AF is never read: it holds the passcodes.
pub fn read_settings(p: &mut dyn SerialPort, slave: u8) -> io::Result<Option<Vec<(u16, u16)>>> {
    let mut out = Vec::new();
    for (a, n) in [(0x1000u16, 0x30u16), (0x1060, 0x30), (0x10C0, 0x30), (0x14B0, 0x3A)] {
        let Some(d) = read_regs(p, slave, a, n)? else { return Ok(None) };
        out.extend(d.chunks(2).enumerate().map(|(i, w)| (a + 2 * i as u16, u16::from_be_bytes([w[0], w[1]]))));
    }
    Ok(Some(out))
}

pub struct Timeouts {
    pub start: Duration,
    pub block: Duration,
    /// How long to wait for the new application to answer after the transfer.
    pub verify: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Timeouts { start: Duration::from_secs(120), block: Duration::from_secs(10), verify: Duration::from_secs(30) }
    }
}

/// Send 0x1626, then stream XMODEM. Ok on the final ACK, Err otherwise. Every byte is logged.
pub fn run_flash(
    p: &mut dyn SerialPort,
    slave: u8,
    body: &[u8],
    log: &mut dyn Write,
    t: &Timeouts,
    say: &mut dyn FnMut(&str),
    progress: &mut dyn FnMut(usize, usize),
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    let t0 = Instant::now();
    let mut lg = |tag: &str, b: &[u8], note: &str| {
        let hex: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
        let _ = writeln!(log, "{:9.3} {tag} {}{note}", t0.elapsed().as_secs_f64(), hex.join(" "));
        let _ = log.flush();
    };
    let io = |e: io::Error| format!("serial error: {e}");
    let mut x = Xmodem::new(body);
    let f = enter_frame(slave);
    // Bytes received before the command are not XMODEM input (the vendor only feeds its handler
    // while 0x1626 is pending), so a stale NAK must not start the transfer.
    std::thread::sleep(Duration::from_millis(30)); // the BMS drops requests sent right after its own reply
    p.clear(serialport::ClearBuffer::Input).map_err(|e| io(e.into()))?;
    p.write_all(&f).map_err(io)?;
    p.flush().map_err(io)?;
    lg("TX", &f, "");
    say("sent enter-bootloader 0x1626. Enter the bootloader if needed (hold power, tap reset; keep holding power). Waiting for the bootloader...");
    let echo = modbus(slave, &[0x10, 0x16, 0x26, 0x00, 0x01]); // FC10 reply of the application
    let mut timeout = t.start;
    loop {
        let end = Instant::now() + timeout;
        let mut chunk = vec![];
        while chunk.is_empty() && Instant::now() < end && !cancelled() {
            let left = end.saturating_duration_since(Instant::now()).min(Duration::from_millis(250));
            chunk = read_some(p, left).map_err(io)?;
        }
        if cancelled() {
            return Err(format!("cancelled at block {}/{}", x.sent, x.n));
        }
        if chunk.is_empty() {
            return Err(format!("timeout after {}/{} blocks ({:.0} s without a control byte)", x.sent, x.n, timeout.as_secs_f64()));
        }
        lg("RX", &chunk, "");
        if x.sent == 0 && chunk.windows(echo.len()).any(|w| w == echo) {
            say("the application acknowledged the command; waiting for the bootloader...");
        }
        match x.on_rx(&chunk) {
            Act::Wait => {
                let text: String = chunk.iter().filter(|&&c| (32..127).contains(&c) || c == 10).map(|&c| c as char).collect();
                if x.sent == 0 && !text.trim().is_empty() {
                    say(text.trim()); // bootloader banner
                }
            }
            Act::Fail(why) => return Err(format!("{why} at block {}/{}", x.sent, x.n)),
            Act::Done => {
                progress(x.n, x.n);
                say(&format!("DONE: {} blocks acknowledged in {:.1} s", x.n, t0.elapsed().as_secs_f64()));
                return Ok(());
            }
            Act::Send(b) => {
                std::thread::sleep(Duration::from_millis(1));
                p.write_all(&b).map_err(io)?;
                p.flush().map_err(io)?; // drain before the next wait (macOS FTDI drops unflushed tails)
                lg("TX", &b[..3], &format!(" .. ({} bytes, block {}/{})", b.len(), x.sent, x.n));
                timeout = t.block;
                progress(x.sent, x.n);
            }
        }
    }
}

/// Save the settings block before the update resets it (owner-only file next to the image).
/// Ok(None) = the device did not return the settings; Err = the file could not be written.
pub fn backup(p: &mut dyn SerialPort, slave: u8, image_path: &str) -> Result<Option<String>, String> {
    let Ok(Some(s)) = read_settings(p, slave) else { return Ok(None) };
    let path = format!("{image_path}.settings-{}.json", now_ms()); // ms: a quick retry must not collide
    let map: std::collections::BTreeMap<String, u16> = s.iter().map(|(a, w)| (format!("{a:#06x}"), *w)).collect();
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(&path)
        .and_then(|mut f| f.write_all(serde_json::to_string(&map).unwrap().as_bytes()))
        .map_err(|e| format!("settings backup failed ({path}: {e}); not flashing"))?;
    Ok(Some(path))
}

/// The whole update as both front ends run it. Order: address range, image trust, probe,
/// compatibility, idle current, settings backup, then 0x1626 + XMODEM (TX/RX log appended to
/// `log_path`), then a read-back of the new version. Every refusal happens before 0x1626 is sent.
#[allow(clippy::too_many_arguments)]
pub fn flash_session(
    img: &Image,
    image_path: &str,
    port: &str,
    slave: u8,
    ov: Overrides,
    t: &Timeouts,
    log_path: &str,
    say: &mut dyn FnMut(&str),
    progress: &mut dyn FnMut(usize, usize),
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    if !(1..=15).contains(&slave) {
        return Err(format!("pack address {slave} is out of range (1..15; 0 is the parallel master)"));
    }
    match img.known {
        Some(k) => say(&format!("image: official file {k}")),
        None if ov.unknown_image => say("WARNING: image is not one of the official files; continuing because of the override"),
        None => return Err("refusing: the image is not one of the official files (corrupt, modified or unknown)".into()),
    }
    let mut p = open(port).map_err(|e| format!("{port}: {e}"))?;
    // With the no-answer override send a single probe: a board already in its bootloader would
    // read our Modbus frames as XMODEM input (they start with 01 = SOH). Unverified either way.
    let dev = if ov.no_answer {
        read_regs_once(&mut *p, slave, 0x1400, 16).map(|o| o.map(|d| parse_device(&d)))
    } else {
        probe(&mut *p, slave)
    }
    .map_err(|e| format!("{port}: {e}"))?;
    match &dev {
        None if !ov.no_answer => return Err("no answer from the BMS application (check cable, address and that RS485 protocol is Modbus)".into()),
        None => say("WARNING: the device did not answer; model NOT checked, continuing because of the override"),
        Some(d) => {
            say(&format!("device: model {}  hardware {}  firmware {}", d.model, d.hw, d.fw));
            match check_device(d, img) {
                Check::Ok => {}
                Check::Refuse(why) => return Err(format!("refusing: {why}")),
                Check::Downgrade(why) if !ov.downgrade => return Err(format!("refusing: {why}")),
                Check::Downgrade(why) => say(&format!("WARNING: {why}; continuing because of the override")),
            }
            match read_current(&mut *p, slave).map_err(|e| e.to_string())? {
                Some(ma) if ma.abs() > MAX_IDLE_CURRENT_MA => {
                    return Err(format!("refusing: pack current is {:.1} A; disconnect load and charger first", ma as f64 / 1000.0))
                }
                Some(ma) => say(&format!("pack current {:.2} A", ma as f64 / 1000.0)),
                None => return Err("refusing: pack current could not be read".into()),
            }
            match backup(&mut *p, slave, image_path)? {
                Some(b) => say(&format!("settings backup: {b}")),
                None => return Err("refusing: the settings could not be read for a backup".into()),
            }
        }
    }
    if cancelled() {
        return Err("cancelled before entering the bootloader".into());
    }
    // Append: the log of a failed attempt is evidence, a retry must not erase it.
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(log_path).map_err(|e| format!("{log_path}: {e}"))?;
    let _ = writeln!(log, "# jkflash {} session, unix {}: {} {} ({} bytes sent), address {slave}, device {dev:?}, {ov:?}",
        env!("CARGO_PKG_VERSION"), now_ms() / 1000, img.model, img.version, img.body().len());
    say(&format!("TX/RX log: {log_path}"));
    run_flash(&mut *p, slave, img.body(), &mut log, t, say, progress, cancelled).map_err(|e| {
        let _ = writeln!(log, "# FAILED: {e}");
        format!("{e}. Do not power the board off. The board may be in the bootloader without a complete application: flash the same file again (if it no longer answers, with the 'device does not answer' override)")
    })?;
    verify_after(&mut *p, slave, img, t.verify, say);
    Ok(())
}

/// Informational read-back after the transfer: the new application should report the image version.
fn verify_after(p: &mut dyn SerialPort, slave: u8, img: &Image, wait: Duration, say: &mut dyn FnMut(&str)) {
    say("waiting for the new firmware to start...");
    let end = Instant::now() + wait;
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(1000));
        if let Ok(Some(d)) = read_regs_once(p, slave, 0x1400, 16).map(|o| o.map(|d| parse_device(&d))) {
            if d.model == img.model && d.fw == img.version {
                say(&format!("verified: device now reports {} V{}", d.model, d.fw));
            } else {
                say(&format!("WARNING: device now reports {} V{}, expected {} V{}", d.model, d.fw, img.model, img.version));
            }
            return;
        }
    }
    say("WARNING: no answer after the update. This is not necessarily a failure: the update resets settings, \
         and the RS485 port protocol may no longer be Modbus. Check the version with the vendor app.");
}

#[cfg(test)]
mod tests;
