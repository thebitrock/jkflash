# jkflash user guide

[Українська версія](user-guide.uk.md)

jkflash updates the firmware of JK-BMS battery management systems over RS485 from a Linux,
Windows or macOS computer.

> **Not verified on a device yet.** A failed or wrong update can leave the BMS without working
> firmware ("bricked"). Use jkflash only on a spare board that you can afford to lose. Never use it
> on a battery that you depend on. While the update runs, the BMS does not protect the battery.

## Contents

1. [Supported devices](#1-supported-devices)
2. [What you need](#2-what-you-need)
3. [Install](#3-install)
4. [Connect the BMS](#4-connect-the-bms)
5. [Update the firmware, step by step](#5-update-the-firmware-step-by-step)
6. [After the update](#6-after-the-update)
7. [If the update fails](#7-if-the-update-fails)
8. [Checks that protect the board](#8-checks-that-protect-the-board)
9. [Command line](#9-command-line)

## 1. Supported devices

| Family | Models | Firmware | Status |
|---|---|---|---|
| JK-PB (energy storage, RS485) | JK-PB1A16S10P, -15P, -20P; JK-PB2A16S10P, -15P, -20P, -30P | V15.x (hardware 15A), V19.x (hardware 19A) | Supported, not verified on a device |
| Other JK-BMS families (BD, B2A/B1A "smart BMS", active balancers) | — | — | Not supported yet: the vendor publishes no firmware files for them, and their update protocol is not known |

jkflash refuses an image when the model or hardware generation does not match the board. More
families are added when their firmware files and update protocol are known.

Firmware files: [jkbms.net → Downloads → Firmware](https://www.jkbms.net/downloads/firmware).
jkflash accepts the encrypted `.jkbms` file as the vendor publishes it, or a decrypted `.bin`.

## 2. What you need

- A **USB–RS485 adapter**. Tested design: FTDI FT2232 ("Dual RS232-HS"). jkflash selects
  its channel A automatically. Other adapters are not tested. Select them manually.
- A **cable** from the adapter to the RS485 socket of the BMS (see [section 4](#4-connect-the-bms)).
- **Power** for the BMS: the battery positive and negative (B+ and B−) only. Balance leads and
  temperature probes can stay disconnected.
- The **firmware file** for exactly your model.
- **No load and no charger.** Only one BMS on the RS485 bus.

## 3. Install

Download the archive for your system from
[Releases](https://github.com/thebitrock/jkflash/releases) and check it against `SHA256SUMS`.
Unpack it and start `jkflash` (`jkflash.exe` on Windows). No installation is needed.

| System | Notes |
|---|---|
| Linux x86_64 / arm64 | glibc 2.35 or newer (Ubuntu 22.04+, Debian 12+, Fedora 36+). Serial access needs your user in the `dialout` group (`uucp` on Arch): `sudo usermod -aG dialout $USER`, then log in again. |
| Windows x86_64 | The binary is not signed: SmartScreen shows a warning ("More info" → "Run anyway"). A console window opens next to the program window. |
| macOS arm64 / x86_64 | The binary is not signed or notarized. Allow it once: `xattr -d com.apple.quarantine jkflash`. |

## 4. Connect the BMS

- **Socket.** The vendor firmware page and PC software manual say **RS485-1**: of the two
  rightmost RJ45 sockets on the communication board, the left one. The board specification names
  RS485-2 instead. The documents conflict, and jkflash has not been tried on either socket yet.
  Start with RS485-1.
- **Not Ethernet.** The socket has an RJ45 shape, but never connect it to a computer network port.
- **Pinout** (both RS485 sockets): pins 1 and 8 = B, pins 2 and 7 = A, pins 3 and 6 = GND,
  pins 4 and 5 not connected.
- **Address.** Set DIP switch 1 to ON and switches 2, 3 and 4 to OFF. This is address 1. Do not
  use parallel (master/slave) mode.

## 5. Update the firmware, step by step

The window has the form on the left and the guide on the right. The numbered sections of the form
match the steps of the guide, and the current step is highlighted in both. The **Guide** button
hides or shows the guide. Select the language at the top right.

### Step 1. Choose the firmware file

Click **Browse…** or drag the file onto the window. jkflash decrypts and checks the file and
shows the model, the version and the number of blocks.

- **Official image** (green): the file is identical to an official vendor file.
- **Unknown image** (warning): the file is damaged, changed, or not in the list of official
  files. Download it again from the vendor site.

![Empty window](img/en-empty.png)

![File selected](img/en-image.png)

### Step 2. Connect and read the device

Select the port. The RS485 adapter is marked and selected automatically when there is exactly
one. Select address **1**, then click **Read device**. jkflash shows the model, hardware and
firmware of the board and the result of the check:

- **compatible**: you can continue;
- **not a newer version**: the file is the same or an older version. To install it anyway,
  enable the override in **Advanced**;
- **refused**: wrong model or wrong hardware generation. No setting can override this, because
  that image would brick the board.

![Device read, compatible](img/en-device.png)

![Not a newer version (light theme)](img/en-light.png)

### Step 3. Check the setup

jkflash cannot check these three conditions, so you confirm them:

- only this one BMS is on the RS485 bus (the firmware blocks have no address);
- no load and no charger are connected (the BMS does not protect the battery during the update);
- power will not be interrupted (an interrupted update leaves the board without firmware).

The boxes are cleared after every attempt.

### Step 4. Flash

Type the model name exactly as shown and click **Flash**. Read the confirmation and click
**Flash** again.

![Confirmation](img/en-confirm.png)

jkflash then reads the board again, checks the battery current, saves all settings to a backup
file next to the firmware file, sends the enter-bootloader command and transfers the firmware
in 128-byte blocks. Do not close the window and do not unplug anything while the blocks are sent.

![Flashing](img/en-flashing.png)

**Cancel** asks before it stops, because a stopped transfer leaves the board in the bootloader.

![Cancel during the update](img/en-cancel.png)

If the progress stays at "Waiting for the bootloader", use the vendor's forced-update sequence:
press and hold the BMS power button, briefly press the blue-and-white reset button immediately
left of the DIP switches, and keep holding the power button during the update. Release it only
after the confirmation beep. The BMS then switches off: press the power button again. jkflash
waits up to 2 minutes for the bootloader.

The vendor's 8-digit unlock code ("Force Updating" in JK-BMS-MONITOR) is not needed.

## 6. After the update

![Update finished](img/en-done.png)

- jkflash waits about 30 s and reads the version back. If the board does not answer, that is not
  necessarily a failure: the update resets all settings, and the RS485 port protocol can change.
  Check the version with the vendor app.
- **All settings are reset to factory values.** Restore them (cell count, capacity, voltages,
  currents, temperatures) from the backup file
  (`<firmware file>.settings-<time>.json`) before you connect a load or a charger. Until then the
  BMS can show "Cell Count is Not Equal to Settings" or "Temp Sensor Abnormal".
- The transfer log (`<firmware file>.flash.log`) records every byte sent and received.

## 7. If the update fails

![Update failed](img/en-error.png)

- **Do not power the board off.** It can be in the bootloader without complete firmware.
- Flash the same file again. If the board no longer answers, enable **Advanced → The device does
  not answer**. Then jkflash cannot check the model: make sure the file matches the label on the
  board.
- Keep the transfer log. A retry adds to the log and does not overwrite it.

## 8. Checks that protect the board

All checks run in the program core, the same for the window and the command line, before
anything is sent to the bootloader.

| Check | Why | Can be overridden |
|---|---|---|
| The file decrypts and passes its checksum; version, model, model code, start vectors and vendor expiry are valid | A damaged or foreign file never reaches the board | No |
| The file is one of the official images (SHA-256) | A `.bin` has no checksum of its own | **Advanced → Allow an unknown image** |
| Board model = file model | Another model has other hardware | No |
| Major version and hardware generation (15A / 19A) match | V15 and V19 are different hardware | No |
| File version is newer than the board version | Vendor rule | **Advanced → Allow the same or an older version** |
| Battery current ≤ 0.5 A | No protection during the update | No |
| Settings backup written | The update resets settings | No |
| The board answers | Without an answer the model cannot be checked | **Advanced → The device does not answer** |
| Model name typed, confirmation, three checklist boxes | A deliberate action | No |

## 9. Command line

```
jkflash                                   # open the window
jkflash ports                             # list serial ports; the RS485 adapter is marked *
jkflash info  FILE.jkbms                  # check a file, send nothing
jkflash flash FILE.jkbms --confirm JK-PB2A16S20P [--port P] [--slave 1..15]
              [--allow-no-answer] [--allow-downgrade] [--allow-unknown-image]
```

`jkflash --help` lists all options.
