# LibrePods for Linux · Personal fork

This is my personal fork of [LibrePods](https://github.com/librepods-org/librepods). I use it with my AirPods Pro 3 on Linux. **Feel free to use it, fork it, and adapt it to your setup** under the [AGPL-3.0 license](LICENSE).

My changes focus on the [Rust desktop app](linux-rust/README.md). Thanks to the original LibrePods team and contributors for making this possible.

[Feature availability](#feature-availability) · [Build and install](linux-rust/README.md#build-and-install) · [Microphone setup](linux-rust/README.md#high-resolution-airpods-microphone) · [Hearing and transparency](linux-rust/README.md#hearing-and-transparency-controls)

![LibrePods Audio tab in dark mode with ear status, earbud and case battery levels, noise control modes, live heart-rate graph and CSV export](linux-rust/screenshots/audio.png)

## What's new in this fork

- **Desktop controls.** Use the redesigned sidebar, launcher and battery tray icon. A single press now toggles playback alongside the existing double and triple press actions.
- **High-resolution microphone.** Select the input named after your AirPods and keep stereo playback while recording. This builds on [LibrePods PR #655](https://github.com/librepods-org/librepods/pull/655).
- **Device settings.** Adjust press timing, swipe length, tone volume and Adaptive Audio strength. Customize transparency separately for each ear.
- **Heart rate monitoring.** Stream heart rate readings from supported AirPods in the **Audio** tab, view live and historical graphs, export any time range to CSV, keep a local SQLite log, and automatically resume monitoring after restarts, reconnects, and taking both earbuds out and putting them back in.
- **Per-ear status.** The overview names which bud is in ear or out, and smoothly animates the matching earbud in the illustration.
- **Bluetooth settings.** A switch in Settings turns Bluetooth on or off, and Apple Vendor ID spoofing is available in the app. Two-device Bluetooth multipoint works with spoofing enabled. Changing the Vendor ID restarts Bluetooth and affects all devices on the computer.

## Feature availability

This compares the [official LibrePods Linux Rust app](https://github.com/librepods-org/librepods/tree/672e65ad36eebf21ff1c1a508066f9197ee56d17/linux-rust) with this fork. The Android column follows the [official feature list](https://github.com/librepods-org/librepods/blob/89356c08cea3db0b6b54792d9329d09a87cc85fa/README.md#feature-availability). The [Android stem actions](https://github.com/librepods-org/librepods/blob/89356c08cea3db0b6b54792d9329d09a87cc85fa/android/app/src/main/java/me/kavishdevar/librepods/data/StemAction.kt#L33) are listed separately in the source.

✅ Available or enabled · ❌ Unavailable · ⚪ Off · 🔒 Conditional · 🧪 Experimental · ❓ Unconfirmed

**Optional** features need to be turned on. **Conditional** features depend on firmware, Bluetooth identity, or an existing hearing profile.

| Feature | ⚪ Official Linux | This Linux fork | ⚪ Official Android |
| --- | --- | --- | --- |
| Listening modes, ear detection, battery levels and renaming | ✅ Available | ✅ Available | ✅ Available |
| Per-ear ear status and animated earbud illustration | ❌ No | ✅ **Available** | ❓ Unconfirmed |
| Automatic connection to paired AirPods | ✅ Available | ✅ Available | ✅ Available |
| Conversation Awareness and Personalized Volume | ✅ Available | ✅ Available | ✅ Available |
| Allow Off listening mode | ✅ Available | ✅ Available | ✅ Available |
| Single press to play or pause through LibrePods | Desktop handles it | ✅ **Optional** | ✅ Available |
| Double press for next track, triple press for previous | ✅ Optional | ✅ Optional | ✅ Available |
| Choose which listening modes a long press cycles through | ❌ No | ✅ **Available** | ✅ Available |
| Press speed, hold duration, volume swipe and one-ear noise cancellation | ❌ No | ✅ **Available** | ✅ Available |
| Microphone side and pause when falling asleep | ❌ No | ✅ **Available** | ✅ Available |
| Loud Sound Reduction | ❌ No | 🔒 **Conditional** | 🔒 Conditional |
| Custom Transparency, Conversation Boost and per-ear adjustments | ❌ No | 🔒 **Conditional** | 🔒 Conditional |
| Hearing Aid and audiogram adjustments | ❌ No | 🔒 **Conditional** | 🔒 Conditional |
| Apple Vendor ID spoofing | Manual BlueZ configuration | ✅ **Optional in Settings** | 🔒 Conditional |
| Two-device Bluetooth multipoint | 🔒 Conditional | ✅ **Verified with Apple Vendor ID spoofing** | 🔒 Conditional |
| High-resolution microphone with stereo playback | 🧪 [Experimental PR](https://github.com/librepods-org/librepods/pull/655) | ✅ **Verified on AirPods Pro 3** | 🧪 Experimental recorder |
| Head gestures for calls | ❌ No | ❌ No | ✅ Available |
| Heart rate monitoring, local history, CSV export and automatic re-arm | ❌ No | ✅ **Available** | 🧪 Experimental |
| Head-tracked spatial audio and Find My | ❓ Unconfirmed | ❌ No | ❓ Unconfirmed |

The older [Qt app and hearing script](https://github.com/librepods-org/librepods/blob/89356c08cea3db0b6b54792d9329d09a87cc85fa/linux/README.md#hearing-aid) are separate from the Rust app. This fork puts the hearing controls in the desktop window. The [official Rust stem handler](https://github.com/librepods-org/librepods/blob/672e65ad36eebf21ff1c1a508066f9197ee56d17/linux-rust/src/devices/airpods.rs#L353) already handles track skipping.

### What’s enabled on my Linux setup

I verified that the high-resolution microphone works while stereo playback stays active on my AirPods Pro 3 with PipeWire, and that two-device Bluetooth multipoint works with Apple Vendor ID spoofing enabled. Installing the fork keeps your existing preferences.

| Setting | Fresh install | My setup |
| --- | --- | --- |
| AirPods press controls | ⚪ Off | ✅ On |
| Prefer AAC for music | ⚪ Off | ✅ On |
| High-resolution microphone | ⚪ Off | ✅ On |
| Automatic microphone gain | ✅ On when using the high-resolution mic | ✅ On |
| Restore both earbuds after recording | ✅ On when using the high-resolution mic | ✅ On |
| Pause Conversation Awareness during recording | ⚪ Off | ⚪ Off |
| Low battery notifications | ✅ On | ✅ On |
| Apple Vendor ID spoofing | Uses the existing BlueZ configuration | ✅ On |
| Two-device Bluetooth multipoint | Requires Apple Vendor ID spoofing | ✅ Verified |
| Hearing Aid | Uses the existing AirPods setting | ⚪ Off, unenrolled |

See [microphone setup](linux-rust/README.md#high-resolution-airpods-microphone) for PipeWire requirements. If the AirPods refuse a settings request, see [Hearing and Transparency](linux-rust/README.md#hearing-and-transparency-controls). Opening that tab reads settings. It does not enable Hearing Aid.

## Screenshots

The desktop app has three tabs. **Audio** shows per-ear status, battery levels, listening modes, live heart-rate monitoring and CSV export. **Controls** groups press, swipe and accessibility settings. **Hearing** includes an eight-band transparency equalizer with separate left and right controls, linked edits, and Apply and Revert buttons. The layout adapts to narrow windows and follows the desktop theme.

| [Controls](linux-rust/screenshots/controls.png) | [Hearing](linux-rust/screenshots/hearing.png) |
| --- | --- |
| ![Press speed, swipe length, tone volume and audio accessibility settings](linux-rust/screenshots/controls.png) | ![Dark theme showing the eight-band transparency equalizer and left and right ear controls](linux-rust/screenshots/hearing.png) |

Screenshots show the Linux app with a connected AirPods Pro and live readings. Select an image to see it at full size.

## Other versions

The [older Qt app](linux/README.md) and the [Android app](android/) are also in this repository. The Android notes below come from the upstream project. For the desktop features shown above, build the app in `linux-rust`.

### Android

#### Screenshots

|                                                                                        |                                                   |                                                                             |
| -------------------------------------------------------------------------------------- | ------------------------------------------------- | --------------------------------------------------------------------------- |
| ![Settings 1](/android/imgs/settings-1.png)                                            | ![Settings 2](/android/imgs/settings-2.png)       | ![Debug Screen](/android/imgs/debug.png)                                    |
| ![Battery Notification and QS Tile for NC Mode](/android/imgs/notification-and-qs.png) | ![Popup](/android/imgs/popup.png)                 | ![Head Tracking and Gestures](/android/imgs/head-tracking-and-gestures.png) |
| ![Long Press Configuration](/android/imgs/long-press.png)                              | ![Widget](/android/imgs/widget.png)               | ![Customizations 1](/android/imgs/customizations-1.png)                     |
| ![Customizations 2](/android/imgs/customizations-2.png)                                | ![accessibility](/android/imgs/accessibility.png) | ![transparency](/android/imgs/transparency.png)                             |
| ![hearing-aid](/android/imgs/hearing-aid.png)                                          | ![hearing-test](/android/imgs/hearing-test.png)   | ![hearing-aid-adjustments](/android/imgs/hearing-aid-adjustments.png)       |


here's a very unprofessional demo video

https://github.com/user-attachments/assets/43911243-0576-4093-8c55-89c1db5ea533

#### Root Requirement

> [!CAUTION]
> **You must have a rooted device with Xposed to use LibrePods on Android.** This is due to a [bug in the Android Bluetooth stack](https://issuetracker.google.com/issues/371713238). Please upvote the issue by clicking the '+1' icon on the IssueTracker page.
> 
> There are **no exceptions** to the root requirement until Google merges the fix.

Until then, you must xposed. I used to provide a non-xposed method too, where the module used overlayfs to replace the bluetooth library with a locally patched one, but that was broken due to how various devices handled overlayfs and a patched library. With xposed, you can also enable the DID hook enabling a few extra features.

## Bluetooth DID (Device Identification) Hook

Turns out, if you change the manufacturerid to that of Apple, you get access to several special features!

### Multi-device Connectivity

Upto two devices can be simultaneously connected to AirPods, for audio and control both. Seamless connection switching. The same notification shows up on Apple device when Android takes over the AirPods as if it were an Apple device ("Move to iPhone"). Android also shows a popup when the other device takes over.

### Accessibility Settings and Hearing Aid

Accessibility settings like customizing transparency mode (amplification, balance, tone, conversation boost, and ambient noise reduction), and loud sound reduction can be configured.

All hearing aid customizations can be done from Android, including setting the audiogram result. The app doesn't provide a way to take a hearing test because it requires much more precision. It is much better to use an already available audiogram result. 

To enable these features, enable App Settings -> `act as Apple Device`.

#### A few notes

- Due to recent AirPods' firmware upgrades, you must enable `Off listening mode` to switch to `Off`. This is because in this mode, louds sounds are not reduced.

- If you have take both AirPods out, the app will automatically switch to the phone speaker. But, Android might keep on trying to connect to the AirPods because the phone is still connected to them, just the A2DP profile is not connected. The app tries to disconnect the A2DP profile as soon as it detects that Android has connected again if they're not in the ear.

- When renaming your AirPods through the app, you'll need to re-pair them with your phone for the name change to take effect. This is a limitation of how Bluetooth device naming works on Android.

- If you want the AirPods icon and battery status to show in Android Settings app, install the app as a system app by using the root module.

## License

LibrePods - AirPods liberated from Apple’s ecosystem
Copyright (C) 2025 LibrePods contributors

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as published
by the Free Software Foundation, either version 3 of the License.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
GNU Affero General Public License for more details.

You should have received a copy of the GNU Affero General Public License
along with this program over [here](/LICENSE). If not, see <https://www.gnu.org/licenses/>.

All trademarks, logos, and brand names are the property of their respective owners. Use of them does not imply any affiliation with or endorsement by them. All AirPods images, symbols, and the SF Pro font are the property of Apple Inc.
