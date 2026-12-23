# Kobo Sage (N778) Hardware Reference

Observed from connected target device (`/Volumes/KOBOeReader/.kobo/version`):

```text
N7784AF011944,4.9.56,4.38.23852,4.9.56,4.9.56,00000000-0000-0000-0000-000000000383
```

## Specs & Platform Details

* **Model:** Kobo Sage (`N778`, product ID `383`, codename `cadmus`)
* **SoC:** Allwinner B300 — quad-core ARM Cortex-A53 @ 1.8 GHz
* **Userland ABI:** 32-bit `armhf` (`armv7-unknown-linux-musleabihf` static binary recommended to avoid glibc version mismatches with Kobo's firmware)
* **Linux Kernel:** `4.9.56` (Allwinner Sunxi kernel)
* **Firmware:** `4.38.23852`
* **RAM / Storage:** 1 GB RAM / 32 GB onboard eMMC (`/mnt/onboard` mounted via FAT32 over USB)
* **Display:** 8.0" flush E Ink Carta 1200, `1440×1920` @ 300 PPI (8-bit grayscale / 16 levels of gray)
* **EPDC Quirk:** Uses Allwinner's **Sunxi** e-ink display driver (`/dev/disp` + Sunxi ioctls) rather than older Kobo NXP/i.MX `mxcfb` ioctls. Wrapping **FBInk** (`NiLuJe/FBInk`) handles Sunxi waveform modes (`A2`, `DU`, `GL16`, `GC16`) and rotation/stride cleanly.
* **Inputs:**
  * Capacitive multi-touch digitizer (`/dev/input/event*`)
  * Two physical page-turn buttons + power button (`/dev/input/event*`)
  * Active stylus using **MPP 2.0** (Microsoft Pen Protocol — pressure, tilt, side/eraser button via Linux `evdev`)
* **Lighting:** Dual-tone ComfortLight PRO (white + amber LEDs exposed via sysfs/ntx_io)

## On-Device Layout & Safe Launch

* User partition on device: `/mnt/onboard` (mounted on macOS as `/Volumes/KOBOeReader`)
* NickelMenu config: `/mnt/onboard/.adds/nm/`
* Eidolon install directory: `/mnt/onboard/.adds/eidolon/`
* **Safe launch rule:** Launch via NickelMenu script that stops `nickel` (and `sickel` watchdog if needed), runs `eidolon`, and restores `nickel` on exit/crash so the device can never soft-brick.
* **macOS deploy note:** Always set `COPYFILE_DISABLE=1` when copying files to `/Volumes/KOBOeReader` to prevent macOS `._*` AppleDouble files from polluting `.adds/nm/`.
