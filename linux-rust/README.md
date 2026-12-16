# LibrePods for Linux (Rust)

This is my personal fork of [LibrePods](https://github.com/librepods-org/librepods).
Feel free to use and modify it under the [AGPL-3.0 license](../LICENSE).

[Compare feature availability and defaults with official LibrePods](../README.md#feature-availability)

![Audio overview with ear status, battery levels, listening modes and heart-rate monitoring](screenshots/audio.png)

## Build and install

From the repository root, use a recent stable Rust toolchain with edition 2024
support. Install your distribution's development packages for D-Bus, PulseAudio
client libraries and FFmpeg, along with pkg-config and libclang.

```sh
cd linux-rust
cargo build --release --locked
./target/release/librepods
```

For a launcher entry and icons, run `just install` from this directory with
[just](https://github.com/casey/just) installed. The default prefix is
`~/.local`. Make sure `~/.local/bin` is on your PATH.

## Stem controls

Enable **Settings → Controls → AirPods press controls** to let LibrePods
handle playback. Turn it off if you prefer your desktop's media controls.

| Gesture | Action |
| --- | --- |
| Single press | Play or pause |
| Double press | Next track |
| Triple press | Previous track |
| Press and hold | Cycle through the selected listening modes |

Open **Controls → Press and Hold** on the device page to select at least
two modes. The Controls tab also includes press timing and volume swipe
options when the AirPods report support for them.

![Controls tab with press, swipe and accessibility settings](screenshots/controls.png)

## Heart rate and ear status

Turn on **Heart rate monitoring** in the **Audio** tab to stream readings
from supported AirPods, such as AirPods Pro 3. The card shows **Waiting**
until the first sample arrives, then displays the live BPM. The setting is
saved, so monitoring starts automatically after an app restart and whenever
the AirPods reconnect while the setting is on. Turn it off to stop the stream.
The stream also pauses when the AirPods disconnect and resumes on reconnect,
and it automatically re-arms after both earbuds are taken out and put back in.

The card graphs the last minute of live readings and lets you pick any past
monitoring session from the dropdown. Hover over the graph to see a reading
and its time. Every validated reading is saved locally in
`~/.local/share/librepods/heart-rate.sqlite3` (`sessions` and `samples`
tables). Readings are recorded while monitoring is on and LibrePods is
running, and the history is kept across app restarts.

Use **Export CSV** in the same card to export readings for a local time range.
Enter **From** and **To** as `YYYY-MM-DD HH:MM` (a date alone also works) and
leave a field blank for no limit; the end minute is included. The CSV is saved
to Downloads as `librepods-heart-rate-YYYYMMDD-HHMMSS.csv` with local and Unix
timestamps, session ID, device address, BPM, and confidence.

The overview status and illustration track each ear separately. When one bud
is out of the ear or in the case, the status names it (for example
**left in ear, right out of ear**) and that bud smoothly fades and dips out of
the active state in the paired earbud illustration. Moving it back into the ear
animates it back to full brightness.

## High-resolution AirPods microphone

✅ **Verified on AirPods Pro 3 with PipeWire.** I tested recording through the
high-resolution microphone while stereo playback stayed active.

Enable **AirPods high-resolution microphone** in Settings and choose the input
with the same name as the connected AirPods. The input is available while
LibrePods is running and starts the AirPods microphone only when an application
uses it. The system needs PipeWire's PulseAudio compatibility server
(`pipewire-pulse`), WirePlumber for Bluetooth audio management, and FFmpeg's
AAC-ELD decoder. The input's internal name stays `AirPodsHiRes` so that saved
audio preferences survive reconnects. A renamed AirPods input is updated the
next time LibrePods reconnects to the device.

On WirePlumber systems LibrePods manages the user configuration file
`wireplumber/wireplumber.conf.d/52-librepods-hires.conf` under the user's
configuration directory. The rules apply only to the selected AirPods: they
prevent automatic switching to the headset profile and hide its old Bluetooth
microphone. Disabling the feature removes the managed file. WirePlumber is
restarted only when the rules change, which briefly interrupts audio. LibrePods
will not overwrite or remove a file with unrecognized contents.

Some AirPods can leave one earbud silent when the high-resolution microphone
stops. **Restore both earbuds after recording** enables the known workaround:
reconnect the A2DP audio profile after capture ends. This briefly interrupts
playback and may not work for every device; disable the option to avoid the
interruption. The underlying protocol issue is still under investigation:
https://github.com/mstroecker/Cymba/issues/212

**Automatic microphone gain** adjusts the input level. You can also pause
Conversation Awareness while recording and restore it afterward. The Linux
microphone implementation builds on [LibrePods PR #655](https://github.com/librepods-org/librepods/pull/655).

## Hearing and transparency controls

Select your AirPods in the sidebar. **Audio** shows battery levels and listening
modes. **Controls** groups press, swipe and accessibility options. **Hearing**
loads the equalizers the first time you open it. Use **Reload** to refresh.

![Hearing tab with transparency equalizer and hearing aid adjustments](screenshots/hearing.png)

**Customize transparency** has an eight-band equalizer. Its bands
are numbered because their frequencies have not been confirmed. The **Hearing
aid adjustments** card shows your audiogram and stays read-only until the
AirPods have a hearing aid profile.

Choose **Left** or **Right**. **Link ears** mirrors new edits to the other ear
and leaves existing differences alone. Drag a slider or type a precise value
in its box. Hold Shift while dragging a frequency slider for finer steps.
Ctrl-click a slider to restore the selected ear's loaded value.

**Apply** saves both ears on that card and checks the result with the AirPods.
**Revert** discards that card's unsaved edits. To use the equalizer in
Transparency mode, turn on **Use custom settings** and select **Apply**.
Loud sound reduction takes effect separately when you toggle it.

These controls use a separate Bluetooth settings channel. LibrePods retries a
stale or temporarily refused channel and keeps an open channel while the
AirPods remain connected. If loading fails, **Reload** tries again without
interrupting audio. **Reconnect & load** briefly disconnects the AirPods and
interrupts audio, so use it when you can pause playback. If that does not help,
check Apple Vendor ID spoofing. The AirPods can cache the computer's previous
identity, so you may need to pair them again after enabling it.

Turning on Hearing Aid disables custom transparency. LibrePods can turn
Hearing Aid off again, but it cannot undo the initial enrollment. The app
does not perform a hearing test.

## Bluetooth power

Use the **Bluetooth** switch in **Settings → General** to turn the Bluetooth
adapter on or off. Turning it off disconnects AirPods and stops audio until
Bluetooth is turned back on.

## Apple Vendor ID spoofing

Open **Settings → Bluetooth (advanced) → Apple Vendor ID spoofing** to
change how the computer identifies itself to Bluetooth devices. This
requires administrator authorization and restarts Bluetooth. It affects
all paired devices, and some may need to be paired again. With spoofing
enabled, two-device Bluetooth multipoint works.

## Icon assets

The launcher and sidebar use [the winged earbud logo](assets/icon.svg).
The window and status tray also need PNGs. After editing the SVGs, run
`sh assets/render-icons.sh` with librsvg installed and rebuild LibrePods.
The small symbols in `assets/icons` follow the app theme.
