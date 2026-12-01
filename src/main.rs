//! jkflash: JK-BMS firmware flasher over RS485 (JK-PB family supported). NOT verified on a device yet.
//! Only flash a board you can afford to brick — never a battery you depend on.

use jkflash::*;
use std::time::Duration;

mod gui;

const USAGE: &str = "usage:
  jkflash                             open the window (same as `jkflash gui`)
  jkflash ports                       list serial ports (the RS485 adapter is marked *)
  jkflash info IMAGE [--slave N]      validate an image and show the frames (sends nothing)
  jkflash flash IMAGE --confirm MODEL [--port P] [--slave N]
                [--allow-no-answer] [--allow-downgrade] [--allow-unknown-image]
                [--start-timeout S] [--block-timeout S] [--log FILE]
IMAGE = encrypted .jkbms or decrypted .bin.
Always refused, no override: wrong model, wrong major/hardware version, pack current above 0.5 A,
settings backup impossible. Narrow overrides:
  --allow-no-answer      the application does not answer (board already in the bootloader);
                         the model is NOT checked then: match the board's label yourself
  --allow-downgrade      same or older version than the device
  --allow-unknown-image  the image is not one of the 17 official files (sha256)";

struct Args {
    pos: Vec<String>,
    opts: std::collections::HashMap<String, String>,
    flags: std::collections::HashSet<String>,
}

fn parse_args() -> Args {
    let (mut pos, mut opts, mut flags) = (vec![], std::collections::HashMap::new(), std::collections::HashSet::new());
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--allow-no-answer" | "--allow-downgrade" | "--allow-unknown-image" | "-h" | "--help" => { flags.insert(a); }
            "--confirm" | "--port" | "--slave" | "--start-timeout" | "--block-timeout" | "--log" => {
                let v = it.next().unwrap_or_else(|| die(&format!("{a} needs a value")));
                opts.insert(a, v);
            }
            s if s.starts_with('-') => die(&format!("unknown option {s}\n{USAGE}")),
            _ => pos.push(a),
        }
    }
    Args { pos, opts, flags }
}

fn die(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(1)
}

fn num<T: std::str::FromStr>(a: &Args, k: &str, def: T) -> T {
    a.opts.get(k).map(|v| v.parse().unwrap_or_else(|_| die(&format!("{k}: bad number {v:?}")))).unwrap_or(def)
}

pub fn hexs(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")
}

fn main() {
    let a = parse_args();
    if a.flags.contains("-h") || a.flags.contains("--help") {
        println!("{USAGE}");
        return;
    }
    match a.pos.first().map(String::as_str).unwrap_or("gui") {
        "gui" => gui::run(),
        "ports" => {
            for p in ports() {
                println!("{} {:<24} {}", if p.adapter { "*" } else { " " }, p.name, p.label);
            }
        }
        cmd @ ("info" | "flash") => {
            let path = a.pos.get(1).unwrap_or_else(|| die(USAGE));
            let slave: u8 = num(&a, "--slave", 1);
            if !(1..=15).contains(&slave) {
                die("--slave must be 1..15 (0 is the parallel master, not reachable from a PC)");
            }
            let img = Image::load(path).unwrap_or_else(|e| die(&e));
            let x = Xmodem::new(img.body());
            println!("image: model {}  firmware {}  size {}  body {}  blocks {}  validity {}",
                img.model, img.version, img.data.len(), img.body().len(), x.n,
                if img.validity_h == 0 { "none".into() } else { format!("{} h", img.validity_h) });
            match img.known {
                Some(k) => println!("official    : yes ({k})"),
                None => println!("official    : NO - not one of the official files (sha256 {})", sha256_hex(&img.data)),
            }
            println!("enter frame : {}", hexs(&enter_frame(slave)));
            println!("block 1     : {} ... ({} bytes)", hexs(&x.block(0)[..12]), x.block(0).len());
            let last = x.block(x.n - 1);
            println!("last block  : .. {} ({} bytes)", hexs(&last[last.len() - 8..]), last.len());
            if cmd == "info" {
                println!("nothing was sent. To flash: jkflash flash {path} --confirm {}", img.model);
                return;
            }
            if a.opts.get("--confirm") != Some(&img.model) {
                die(&format!("refusing: --confirm must be exactly {:?}", img.model));
            }
            let port = a.opts.get("--port").cloned().unwrap_or_else(|| default_port().unwrap_or_else(|e| die(&e)));
            let log_path = a.opts.get("--log").cloned().unwrap_or(format!("{path}.flash.log"));
            let secs = |k: &str, def: f64| {
                let v: f64 = num(&a, k, def);
                if !(v > 0.0 && v <= 3600.0) { die(&format!("{k} must be 0..3600 s")) }
                Duration::from_secs_f64(v)
            };
            let t = Timeouts { start: secs("--start-timeout", 120.0), block: secs("--block-timeout", 10.0), ..Default::default() };
            let ov = Overrides {
                no_answer: a.flags.contains("--allow-no-answer"),
                downgrade: a.flags.contains("--allow-downgrade"),
                unknown_image: a.flags.contains("--allow-unknown-image"),
            };
            let r = flash_session(&img, path, &port, slave, ov, &t, &log_path,
                &mut |s| println!("\n{s}"),
                &mut |s, n| { use std::io::Write; print!("\rblock {s}/{n}"); let _ = std::io::stdout().flush(); },
                &|| false);
            match r {
                Ok(()) => println!("Update finished. The settings were reset: restore them from the backup before reconnecting loads."),
                Err(e) => die(&format!("\nFAILED: {e}")),
            }
        }
        _ => die(USAGE),
    }
}
