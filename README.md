# LibrePods for Linux · Personal fork

This is my personal fork of [LibrePods](https://github.com/librepods-org/librepods). I use it with my AirPods Pro 3 on Linux. **Feel free to use it, fork it, and adapt it to your setup** under the [AGPL-3.0 license](LICENSE).

My changes focus on the [Rust desktop app](linux-rust/README.md). Thanks to the original LibrePods team and contributors for making this possible.

[Build and install](linux-rust/README.md#build-and-install) · [Microphone setup](linux-rust/README.md#high-resolution-airpods-microphone) · [Hearing and transparency](linux-rust/README.md#hearing-and-transparency-controls)

![LibrePods Audio tab in dark mode with earbud and case battery levels, noise control modes, Conversation Awareness and Personalized Volume](linux-rust/screenshots/audio.png)

## What's new in this fork

- **Redesigned desktop app.** Switch between Audio, Controls, and Hearing without scrolling through every setting. The interface adapts to narrow windows and follows your desktop's light or dark theme. The launcher and tray have new icons.
- **Stem controls.** Press once to play or pause, twice for the next track, or three times for the previous track. Choose which listening modes to cycle through when you press and hold.
- **High-resolution microphone.** Select the input named after your AirPods while keeping stereo playback. Options include automatic gain, pausing Conversation Awareness during recording, and reconnecting audio if one earbud goes silent afterward. This work builds on [LibrePods PR #655](https://github.com/librepods-org/librepods/pull/655).
- **Accessibility and listening controls.** Adjust press speed, hold duration, swipe length, tone volume, and Adaptive Audio strength. Available controls depend on your model and firmware.
- **Hearing and transparency.** Adjust eight transparency bands per ear, link new edits across both ears, and apply or revert changes. The app also exposes Loud Sound Reduction, Conversation Boost, and Hearing Aid adjustments for an existing profile.
- **Optional Apple Vendor ID spoofing.** Change how the computer identifies itself to Bluetooth devices from Settings. This affects all Bluetooth devices and restarts Bluetooth.

## Screenshots

| [Controls](linux-rust/screenshots/controls.png) | [Hearing](linux-rust/screenshots/hearing.png) |
| --- | --- |
| ![Press speed, swipe length and press-and-hold listening modes](linux-rust/screenshots/controls.png) | ![Light theme showing the eight-band transparency equalizer and left and right ear controls](linux-rust/screenshots/hearing.png) |

Screenshots show the Linux app with sample device data. Select an image to see it at full size.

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
