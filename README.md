# jkflash

JK-BMS firmware flasher over RS485 for Linux, Windows and macOS: a native window (English /
Українська, with the step-by-step guide beside the form) and a command line.

**User guide with screenshots:** [English](docs/user-guide.md) · [Українська](docs/user-guide.uk.md)

![jkflash window](docs/img/en-device.png)

| Family | Status |
|---|---|
| JK-PB (PB1A/PB2A 16S, V15 and V19 hardware) | supported, not verified on a device |
| other JK-BMS families (BD, B1A/B2A smart BMS, balancers) | not yet: no published firmware files and no known update protocol |

> **Not verified on a device yet.** A failed or wrong update can brick the BMS. Use it only on a
> spare board you can afford to lose, never on a battery you depend on. No warranty (MIT license).

Protocol: Modbus FC10 0x1626 = 0 (enter bootloader), then the image without its 12-byte trailer as
checksum XMODEM (128-byte blocks). Same as the vendor updater JK-BMS-MONITOR 3.11 and 2.7.0.22;
file format and protocol: [jkbms/docs/firmware-update.md](https://github.com/thebitrock/jkbms/blob/main/docs/firmware-update.md).

```
jkflash ports                                  # the RS485 adapter (FTDI FT2232 channel A) is marked *
jkflash info  FILE.jkbms                       # validate, show frames, send nothing
jkflash flash FILE.jkbms --confirm JK-PB2A16S20P   # probe, check, back up settings, flash
jkflash                                        # opens the window (drag a .jkbms onto it or Browse…)
```

Checks before anything is sent to the bootloader (all in `flash_session`, shared by CLI and window):

| Check | Why it prevents a brick | Override |
|---|---|---|
| image decrypts (AES + zlib/adler32), version `M.m`, model string, model code at 0x260, Cortex-M vector table at 0x08002000, vendor expiry rule | a damaged or foreign file never reaches the board | none |
| sha256 is one of the 17 official images (V15.42, V19.31, V19.36) | a raw `.bin` has no checksum; a flipped bit would be flashed | `--allow-unknown-image` |
| exactly one FT2232 channel A when `--port` is not given | never talk to the wrong serial device | `--port` |
| address 1–15 | 0 is the parallel master | none |
| device model == image model | other board = other pinout | none |
| device major == image major, hardware `19A` major == image major | V15 and V19 are different hardware | none |
| device minor < image minor | vendor rule | `--allow-downgrade` |
| pack current ≤ 0.5 A (0x1298) | the BMS does not protect the pack while in the bootloader | none |
| settings backup (0x1000–0x111F, 0x14B0–0x1523, owner-only file) written | the update resets settings | none |
| the application answers at all | without it the model cannot be checked | `--allow-no-answer` (one probe only, then 0x1626) |
| typed model confirmation | deliberate action | none |

After the transfer the device is read back (`verified: device now reports …`, informational).
Not enforceable by the tool, the user must ensure: only one pack on the RS485 bus (XMODEM blocks
are not addressed), no load or charger, stable power for the whole update.

## Download

[Releases](https://github.com/thebitrock/jkflash/releases): built by GitHub Actions from the tagged
source for Linux x86_64/arm64, Windows x86_64 and macOS arm64/x86_64, with `SHA256SUMS`.

- **Linux:** glibc 2.35 or newer (Ubuntu 22.04+, Fedora 36+), system OpenGL and Wayland or X11
  libraries. Serial port access needs the `dialout` (Debian/Ubuntu) or `uucp`/`dialout` group.
- **Windows:** the binary is not signed, so SmartScreen warns. A console window opens beside the
  window (it carries the CLI output).
- **macOS:** the binary is not signed or notarized. Allow it once with
  `xattr -d com.apple.quarantine jkflash`.
- Detection of the FTDI adapter is tested on Linux only. On Windows and macOS check the port in
  the list, or pass `--port`.

## Build

`cargo build --release` (Rust stable). Tests: `cargo test`; with `JKFLASH_IMAGES=<dir with the
official .jkbms/.bin files>` they also check every real image. They include end-to-end sessions over
a pty against a simulated BMS and bootloader and every refusal.

Releases: push a tag `vX.Y.Z`; `.github/workflows/build.yml` tests and builds all targets and
publishes a pre-release only when every target succeeded.
