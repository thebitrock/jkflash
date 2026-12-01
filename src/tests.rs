use super::*;

const M: &str = "JK-PB2A16S20P";

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Minimal image that passes `Image::parse`.
fn synth(len: usize, ver: &str, validity_h: i32, built_ms: i64) -> Vec<u8> {
    let mut d: Vec<u8> = (0..len).map(|i| (i * 7) as u8).collect();
    d[0..4].copy_from_slice(&0x2000_6F78u32.to_le_bytes());
    d[4..8].copy_from_slice(&(APP_BASE + 0x101).to_le_bytes());
    d[0x200..0x210].fill(0);
    d[0x200..0x200 + ver.len()].copy_from_slice(ver.as_bytes());
    d[0x250..0x260].fill(0);
    d[0x250..0x250 + M.len()].copy_from_slice(M.as_bytes());
    d[0x260..0x264].copy_from_slice(&73u32.to_le_bytes());
    let t = len - 12;
    d[t..t + 8].copy_from_slice(&built_ms.to_le_bytes());
    d[t + 8..].copy_from_slice(&validity_h.to_le_bytes());
    d
}

#[test]
fn frames() {
    assert_eq!(hex(&enter_frame(1)), "011016260001020000d697");
    assert_eq!(crc16(b"123456789"), 0x4B37);
}

#[test]
fn xmodem_against_simulated_bootloader() {
    let body: Vec<u8> = (0..=255u8).cycle().take(768).chain(*b"tail").collect(); // 7 blocks
    let mut x = Xmodem::new(&body);
    assert_eq!(x.n, 7);
    let mut got = std::collections::BTreeMap::new();
    let mut nak_once = true;
    let mut out = x.on_rx(b"-> bootloader\r\n\x15");
    while let Act::Send(b) = out {
        assert!(b[0] == SOH && b[1] ^ b[2] == 0xFF);
        assert_eq!(b[3..131].iter().fold(0u8, |a, &v| a.wrapping_add(v)), b[131]);
        let last = b.len() == 135;
        assert_eq!(last, b[1] as usize == x.n);
        assert!(!last || b[132..] == [EOT; 3]);
        if b[1] == 3 && nak_once {
            nak_once = false;
            out = x.on_rx(&[NAK]);
            continue;
        }
        got.insert(b[1], b[3..131].to_vec());
        out = x.on_rx(&[ACK]);
    }
    assert_eq!(out, Act::Done);
    let data: Vec<u8> = got.into_values().flatten().collect();
    assert_eq!(&data[..body.len()], &body[..]);
    assert!(data[body.len()..].iter().all(|&b| b == 0xFF));
    assert!(matches!(Xmodem::new(&body).on_rx(&[CAN]), Act::Fail(_)));
    assert_eq!(Xmodem::new(&body).on_rx(b"text only"), Act::Wait);
    // 0x00 (line glitch) and other bytes are skipped, the newest control byte wins
    assert!(matches!(Xmodem::new(&body).on_rx(&[ACK, 0]), Act::Send(_)));
    assert!(matches!(Xmodem::new(&body).on_rx(&[ACK, NAK, 0, 0xFF]), Act::Send(b) if b[1] == 1));
    assert!(matches!(Xmodem::new(&body).on_rx(&[NAK, CAN, 0]), Act::Fail(_)));
    assert_eq!(Xmodem::new(&body).on_rx(&[0, 0, 0]), Act::Wait);
    // FC10 echo of the enter frame from the application: no control byte for address 1
    assert_eq!(Xmodem::new(&body).on_rx(&[0x01, 0x10, 0x16, 0x26, 0x00, 0x01, 0xE4, 0x4A]), Act::Wait);
}

fn dev(model: &str, hw: &str, fw: &str) -> Device {
    Device { model: model.into(), hw: hw.into(), fw: fw.into() }
}

#[test]
fn gates() {
    let img = Image::parse(synth(0x400, "19.36", 0, 0), 0).unwrap();
    assert_eq!(check_device(&dev(M, "19A", "19.30"), &img), Check::Ok);
    assert_eq!(check_device(&dev(M, "", "19.30"), &img), Check::Ok); // hardware field empty: not used
    assert!(matches!(check_device(&dev(M, "19A", "19.36"), &img), Check::Downgrade(_)));
    assert!(matches!(check_device(&dev(M, "19A", "19.40"), &img), Check::Downgrade(_)));
    assert!(matches!(check_device(&dev(M, "15A", "15.40"), &img), Check::Refuse(_)));
    assert!(matches!(check_device(&dev(M, "15A", "19.30"), &img), Check::Refuse(_))); // hardware generation
    assert!(matches!(check_device(&dev("JK-OTHER", "19A", "19.30"), &img), Check::Refuse(_)));
    assert!(matches!(check_device(&dev("JK_PB2A16S20P", "15A", "15.42"), &img), Check::Refuse(_))); // V15 naming
    assert!(matches!(check_device(&dev(M, "19A", "garbage"), &img), Check::Refuse(_)));
    assert!(!expired(0, 0, 9_000_000_000_000_000) && !expired(1000, 1, 1000 + 3_600_000));
    assert!(expired(0, 1, 3_600_001) && expired(7_200_001, 1, 0));
    assert_eq!(split_ver("19.36"), Some((19, 36)));
    assert_eq!(split_ver("19.36.1"), None);
    assert_eq!(split_ver("+19.36"), None);
    assert_eq!(split_ver("19."), None);
}

#[test]
fn image_validation() {
    let now = 1_800_000_000_000;
    assert!(Image::parse(synth(0x400, "19.36", 0, 0), now).is_ok());
    assert!(Image::parse(synth(0x400, "19.36", 24, now - 1000), now).is_ok());
    assert!(Image::parse(synth(0x400, "19.36", 24, now - 25 * 3_600_000), now).unwrap_err().contains("expired"));
    assert!(Image::parse(synth(0x400, "V19", 0, 0), now).unwrap_err().contains("version"));
    assert!(Image::parse(vec![0; 0x100], now).is_err());
    let mut d = synth(0x400, "19.36", 0, 0);
    d[0..4].copy_from_slice(&0x0800_0000u32.to_le_bytes());
    assert!(Image::parse(d, now).unwrap_err().contains("SP"));
    let mut d = synth(0x400, "19.36", 0, 0);
    d[4..8].copy_from_slice(&(APP_BASE + 0x100).to_le_bytes()); // not Thumb
    assert!(Image::parse(d, now).unwrap_err().contains("reset"));
    assert!(decrypt(&[0u8; 64]).is_err());
    let mut d = synth(0x400, "19.36", 0, 0);
    d[0x260..0x264].fill(0xFF);
    assert!(Image::parse(d, now).unwrap_err().contains("model code"));
    assert_eq!(Image::parse(synth(0x400, "19.36", 0, 0), now).unwrap().known, None);
}

/// Every real image under $JKFLASH_IMAGES (recursive) must parse; .jkbms must decrypt to the
/// same bytes as a .bin of the same stem when one exists (reference: node jkbms-decrypt.mjs).
#[test]
fn real_images() {
    let Ok(root) = std::env::var("JKFLASH_IMAGES") else { return eprintln!("JKFLASH_IMAGES not set, skipped") };
    fn walk(d: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() { walk(&p, out) } else if matches!(p.extension().and_then(|x| x.to_str()), Some("bin" | "jkbms")) { out.push(p) }
        }
    }
    let mut files = vec![];
    walk(std::path::Path::new(&root), &mut files);
    let bins: std::collections::HashMap<String, Vec<u8>> = files.iter()
        .filter(|p| p.extension().unwrap() == "bin")
        .map(|p| (p.file_stem().unwrap().to_string_lossy().into_owned(), std::fs::read(p).unwrap())).collect();
    let (mut ok, mut same) = (0, 0);
    for p in &files {
        let img = Image::load(p.to_str().unwrap()).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        assert!(img.model.starts_with("JK"), "{}", p.display());
        let label = img.known.unwrap_or_else(|| panic!("{}: not in the official list", p.display()));
        assert_eq!(label, format!("{} V{}", img.model, img.version));
        if p.extension().unwrap() == "jkbms" {
            if let Some(b) = bins.get(&*p.file_stem().unwrap().to_string_lossy()) {
                assert_eq!(&img.data, b, "{}", p.display());
                same += 1;
            }
        }
        ok += 1;
    }
    eprintln!("{ok} images parsed, {same} decryptions identical to the reference .bin");
    assert!(ok > 0);
    // one flipped bit anywhere in an encrypted file must be rejected, never decrypted to a bad image
    let jk = files.iter().find(|p| p.extension().unwrap() == "jkbms").expect("a .jkbms file");
    let raw = std::fs::read(jk).unwrap();
    for pos in [16, raw.len() / 3, raw.len() / 2, raw.len() - 40] {
        let mut bad = raw.clone();
        bad[pos] ^= 0x01;
        let r = decrypt(&bad).and_then(|d| Image::parse(d, now_ms()));
        assert!(r.as_ref().map_or(true, |i| i.known.is_none()), "bit flip at {pos} accepted as an official image");
    }
}

/// End to end over a pty: the real run_flash IO loop against a simulated bootloader.
// pty-based tests run on Linux only. macOS ptys reject the baud-rate ioctl serialport uses
// (IOSSIOSPEED: "Not a typewriter") and their tcdrain waits for the reader, which made CI hang.
// Real serial adapters do not have either limit; the protocol logic is the same on every OS.
#[cfg(target_os = "linux")]
#[test]
fn run_flash_over_pty() {
    use std::io::{Read, Write};
    let (mut master, mut slave) = serialport::TTYPort::pair().unwrap();
    let body: Vec<u8> = (0..=255u8).cycle().take(768).chain(*b"tail").collect();
    let n = Xmodem::new(&body).n;
    let sim = std::thread::spawn(move || {
        master.set_timeout(Duration::from_secs(5)).unwrap();
        fn rd(m: &mut serialport::TTYPort, k: usize) -> Vec<u8> {
            let mut b = vec![0u8; k];
            m.read_exact(&mut b).unwrap();
            b
        }
        let enter = rd(&mut master, 11);
        let mut blocks = vec![];
        master.write_all(b"-> JKBMS bootloader\r\n").unwrap();
        std::thread::sleep(Duration::from_millis(50));
        master.write_all(&[NAK]).unwrap();
        for i in 1..=n {
            let b = rd(&mut master, if i == n { 135 } else { 132 });
            if i == 4 && blocks.len() == 3 {
                // corrupt line once: NAK, expect the same block again
                master.write_all(&[NAK]).unwrap();
                let again = rd(&mut master, 132);
                assert_eq!(again, b);
            }
            blocks.push(b);
            master.write_all(&[ACK]).unwrap();
        }
        std::thread::sleep(Duration::from_millis(300)); // keep the pty open while the sender drains
        (enter, blocks)
    });
    let (mut said, mut prog) = (vec![], vec![]);
    let t = Timeouts { start: Duration::from_secs(5), block: Duration::from_secs(5), ..Default::default() };
    let mut log = vec![];
    let r = run_flash(&mut slave, 1, &body, &mut log, &t, &mut |s| said.push(s.to_string()), &mut |s, _| prog.push(s), &|| false);
    let (enter, blocks) = sim.join().unwrap();
    r.unwrap();
    assert_eq!(enter, enter_frame(1));
    assert_eq!(*prog.last().unwrap(), n);
    let data: Vec<u8> = blocks.iter().flat_map(|b| b[3..131].to_vec()).collect();
    assert_eq!(&data[..body.len()], &body[..]);
    assert!(said.iter().any(|s| s.contains("bootloader")) && said.last().unwrap().starts_with("DONE"));
    assert!(String::from_utf8(log).unwrap().contains(" RX 06"));
}

#[cfg(target_os = "linux")]
#[test]
fn run_flash_timeout_and_cancel() {
    let (mut master, mut slave) = serialport::TTYPort::pair().unwrap();
    // A silent board, but the master must still read: on macOS tcdrain (flush) on a pty blocks
    // until the other side has read the bytes.
    std::thread::spawn(move || {
        let mut b = [0u8; 256];
        loop { if std::io::Read::read(&mut master, &mut b).is_err() { std::thread::sleep(Duration::from_millis(5)) } }
    });
    let t = Timeouts { start: Duration::from_millis(300), block: Duration::from_millis(300), ..Default::default() };
    let e = run_flash(&mut slave, 1, &[1; 200], &mut vec![], &t, &mut |_| {}, &mut |_, _| {}, &|| false).unwrap_err();
    assert!(e.starts_with("timeout after 0/2"), "{e}");
    let e = run_flash(&mut slave, 1, &[1; 200], &mut vec![], &t, &mut |_| {}, &mut |_, _| {}, &|| true).unwrap_err();
    assert!(e.starts_with("cancelled"), "{e}");
}


/// Simulated BMS on the pty master. As the application it answers FC03 (0x1400 model/hardware/
/// firmware, 0x1298 = `current_ma`, any other word = its own address). After the 0x1626 frame it
/// echoes it, turns into the bootloader (banner, NAK, ACK per block, a 0x00 glitch after every
/// second ACK), and afterwards answers 0x1400 as the new application with `fw_after`.
/// `app = false`: the board is already in the bootloader and ignores Modbus.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
struct Board {
    model: &'static str,
    hw: &'static str,
    fw: &'static str,
    fw_after: &'static str,
    current_ma: i32,
    app: bool,
}

#[cfg(target_os = "linux")]
struct Sim {
    seen_enter: bool,
    data: Vec<u8>,
    read_addrs: Vec<u16>,
    /// Number of Modbus requests that arrived before the 0x1626 frame.
    reads_before_enter: usize,
}

#[cfg(target_os = "linux")]
fn spawn_sim(
    mut m: serialport::TTYPort,
    b: Board,
    n_blocks: usize,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> std::thread::JoinHandle<Sim> {
    use std::io::{Read, Write};
    use std::sync::atomic::Ordering::SeqCst;
    std::thread::spawn(move || {
        m.set_timeout(Duration::from_millis(50)).unwrap();
        let mut q: Vec<u8> = vec![];
        let mut sim = Sim { seen_enter: false, data: vec![], read_addrs: vec![], reads_before_enter: 0 };
        let need = |m: &mut serialport::TTYPort, q: &mut Vec<u8>, k: usize| -> bool {
            let mut buf = [0u8; 512];
            while q.len() < k {
                if stop.load(SeqCst) { return false }
                match m.read(&mut buf) {
                    Ok(n) => q.extend_from_slice(&buf[..n]),
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
            true
        };
        let reply = |m: &mut serialport::TTYPort, f: &[u8], fw: &str, sim: &mut Sim| {
            let (addr, n) = (u16::from_be_bytes([f[2], f[3]]), u16::from_be_bytes([f[4], f[5]]));
            sim.read_addrs.push(addr);
            let mut r = vec![f[0], 3, (2 * n) as u8];
            if addr == 0x1400 {
                let mut d = vec![0u8; 2 * n as usize];
                d[..b.model.len()].copy_from_slice(b.model.as_bytes());
                d[16..16 + b.hw.len()].copy_from_slice(b.hw.as_bytes());
                d[24..24 + fw.len()].copy_from_slice(fw.as_bytes());
                r.extend(d);
            } else if addr == 0x1298 {
                r.extend(b.current_ma.to_be_bytes());
            } else {
                for i in 0..n { r.extend((addr + 2 * i).to_be_bytes()); }
            }
            let c = crc16(&r);
            r.extend(c.to_le_bytes());
            m.write_all(&r).unwrap();
        };
        loop {
            if !need(&mut m, &mut q, 8) { return sim }
            if q[1] != 3 { break }
            let f: Vec<u8> = q.drain(..8).collect();
            if b.app { reply(&mut m, &f, b.fw, &mut sim) } else { sim.read_addrs.push(u16::from_be_bytes([f[2], f[3]])) }
        }
        if !need(&mut m, &mut q, 11) { return sim }
        let f: Vec<u8> = q.drain(..11).collect();
        assert_eq!(f, enter_frame(1));
        sim.seen_enter = true;
        sim.reads_before_enter = sim.read_addrs.len();
        if b.app { m.write_all(&[0x01, 0x10, 0x16, 0x26, 0x00, 0x01, 0xE4, 0x4A]).unwrap() } // FC10 echo
        std::thread::sleep(Duration::from_millis(30));
        m.write_all(b"JK bootloader\r\n\x15").unwrap();
        for i in 1..=n_blocks {
            let k = if i == n_blocks { 135 } else { 132 };
            if !need(&mut m, &mut q, k) { return sim }
            let blk: Vec<u8> = q.drain(..k).collect();
            assert_eq!((blk[0], blk[1]), (SOH, i as u8));
            sim.data.extend_from_slice(&blk[3..131]);
            m.write_all(if i % 2 == 0 { &[ACK, 0][..] } else { &[ACK][..] }).unwrap();
        }
        loop {
            // the new application
            if !need(&mut m, &mut q, 8) { return sim }
            let f: Vec<u8> = q.drain(..8).collect();
            reply(&mut m, &f, b.fw_after, &mut sim);
        }
    })
}

/// The whole session as the CLI and the window run it, against every rule that protects the board.
#[cfg(target_os = "linux")]
#[test]
fn flash_session_end_to_end() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Arc, atomic::{AtomicBool, Ordering::SeqCst}};
    let dir = std::env::temp_dir().join(format!("jkflash-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).to_str().unwrap().to_string();
    let mut img = Image::parse(synth(0x400, "19.36", 0, 0), 0).unwrap();
    img.known = Some("test image"); // the synthetic image stands in for an official one
    let n = Xmodem::new(img.body()).n;
    let t = Timeouts { start: Duration::from_secs(5), block: Duration::from_secs(5), verify: Duration::from_secs(3) };
    let good = Board { model: M, hw: "19A", fw: "19.30", fw_after: "19.36", current_ma: 120, app: true };
    let all = Overrides { no_answer: true, downgrade: true, unknown_image: true };
    let run = |img: &Image, b: Board, ov: Overrides, tag: &str| {
        let (master, slave) = serialport::TTYPort::pair().unwrap();
        let name = slave.name().unwrap();
        drop(slave); // flash_session opens the port by name and takes its exclusive lock
        let stop = Arc::new(AtomicBool::new(false));
        let sim = spawn_sim(master, b, n, stop.clone());
        let mut said = vec![];
        let r = flash_session(img, &path(&format!("{tag}.bin")), &name, 1, ov, &t, &path(&format!("{tag}.log")),
            &mut |s| said.push(s.to_string()), &mut |_, _| {}, &|| false);
        stop.store(true, SeqCst);
        (r, sim.join().unwrap(), said)
    };

    // compatible device: backup, flash, read-back
    let (r, sim, said) = run(&img, good, Overrides::default(), "ok");
    r.unwrap();
    assert!(sim.seen_enter);
    assert_eq!(&sim.data[..img.body().len()], img.body());
    assert_eq!(sim.read_addrs[..sim.reads_before_enter], [0x1400, 0x1298, 0x1000, 0x1060, 0x10C0, 0x14B0], "only these ranges may be read");
    assert!(sim.read_addrs[sim.reads_before_enter..].iter().all(|&a| a == 0x1400));
    assert!(said.iter().any(|s| s.contains("acknowledged")), "{said:?}");
    assert!(said.iter().any(|s| s == "verified: device now reports JK-PB2A16S20P V19.36"), "{said:?}");
    let bk = said.iter().find_map(|s| s.strip_prefix("settings backup: ")).expect("backup line");
    let j: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(bk).unwrap()).unwrap();
    let o = j.as_object().unwrap();
    assert_eq!(o.len(), 0x90 + 0x3A);
    for a in [0x1000u16, 0x111E, 0x14B0, 0x1522] { assert_eq!(o[&format!("{a:#06x}")], a, "{a:#x}"); }
    assert_eq!(std::fs::metadata(bk).unwrap().permissions().mode() & 0o777, 0o600);
    let log = std::fs::read_to_string(path("ok.log")).unwrap();
    assert!(log.starts_with("# jkflash") && log.contains(" RX 06 00") && log.contains("(135 bytes, block"), "{log}");

    // the new firmware reports something else: a warning, not a failure
    let (r, _, said) = run(&img, Board { fw_after: "19.30", ..good }, Overrides::default(), "ok");
    r.unwrap();
    assert!(said.iter().any(|s| s.starts_with("WARNING: device now reports")), "{said:?}");
    assert_eq!(std::fs::read_to_string(path("ok.log")).unwrap().matches("# jkflash").count(), 2, "log must be appended");

    // refusals that NO override can bypass: nothing reaches the bootloader, no log is started
    let unknown = Image::parse(synth(0x400, "19.36", 0, 0), 0).unwrap();
    for (b, why) in [
        (Board { model: "JK-OTHER", ..good }, "model mismatch"),
        (Board { model: "JK_PB2A16S20P", hw: "15A", fw: "15.42", ..good }, "model mismatch"),
        (Board { hw: "15A", fw: "15.42", ..good }, "major version"),
        (Board { hw: "15A", ..good }, "hardware version"),
        (Board { current_ma: -12_000, ..good }, "disconnect load"),
        (Board { current_ma: 3_000, ..good }, "disconnect load"),
    ] {
        let (r, sim, _) = run(&img, b, all, "refused");
        let e = r.unwrap_err();
        assert!(e.contains(why), "{} {} {}: {e}", b.model, b.hw, b.fw);
        assert!(!sim.seen_enter, "{} {}: 0x1626 sent after a refusal", b.model, b.fw);
        assert!(!std::path::Path::new(&path("refused.log")).exists());
    }

    // refusals that a narrow override lifts
    let same = Board { fw: "19.36", ..good };
    let (r, sim, _) = run(&img, same, Overrides { no_answer: true, unknown_image: true, ..Default::default() }, "refused");
    assert!(r.unwrap_err().contains("not newer") && !sim.seen_enter);
    let (r, sim, _) = run(&img, same, Overrides { downgrade: true, ..Default::default() }, "down");
    r.unwrap();
    assert!(sim.seen_enter);
    let (r, sim, _) = run(&unknown, good, Overrides { no_answer: true, downgrade: true, ..Default::default() }, "refused");
    assert!(r.unwrap_err().contains("official") && !sim.seen_enter && sim.read_addrs.is_empty());
    let (r, sim, _) = run(&unknown, good, Overrides { unknown_image: true, ..Default::default() }, "unk");
    r.unwrap();
    assert!(sim.seen_enter);

    // board already in the bootloader: refused without the override; with it, exactly one probe
    let boot = Board { app: false, ..good };
    let (r, sim, _) = run(&img, boot, Overrides::default(), "refused");
    assert!(r.unwrap_err().contains("no answer") && !sim.seen_enter);
    let (r, sim, said) = run(&img, boot, Overrides { no_answer: true, ..Default::default() }, "boot");
    r.unwrap();
    assert!(sim.seen_enter && said.iter().all(|s| !s.starts_with("settings backup")));
    assert_eq!((sim.reads_before_enter, sim.read_addrs[0]), (1, 0x1400), "{:?}", sim.read_addrs);
    assert!(!std::path::Path::new(&path("refused.log")).exists());

    assert!(flash_session(&img, &path("x.bin"), "/nonexistent", 0, all, &t, &path("x.log"), &mut |_| {}, &mut |_, _| {}, &|| false)
        .unwrap_err().contains("out of range"));
    std::fs::remove_dir_all(&dir).unwrap();
}
