# Clanker

Mechanical keyboard sounds and meme soundboard for macOS, written in Rust.

Every key you press plays a sound. Pick one of 48 mechanical switches, or one of 54 memes: Vine Boom, Bomboclat, Huzz, Metal Pipe, FAHHH and more. Meme Roulette plays a different meme on every key. Gamble mode keeps your keyboard silent except for a random 0.5–25% of presses.

## Features

- **Memes:** 54 meme sounds plus Meme Roulette. A new meme cuts off the last one, so fast typing stays readable.
- **Gamble mode:** keys are silent unless they win the roll. You set the odds.
- **48 mechanical switches:** linear, tactile, clicky and playful, each with its own press and release for letters, the space bar and the big keys.
- **Tone pad:** drag between Thock, Clack, Warm and Bright.
- **Spatial audio:** left keys play on the left, right keys on the right.
- **Humanise and rhythm:** small natural variation, and harder presses when you type fast.
- **Ambience:** rain, ocean, fireplace and brown noise loops, with their own volume.
- **Live notch:** words per minute or a level meter beside the notch, and quick controls when you point at it. Macs without a notch get a small island.
- **Mini keyboard:** a tiny keyboard that lights up as you type, following your cursor or sitting in a corner.
- **Haptics:** taps from the Force Touch trackpad for clicks, scrolling or typing.
- **Rules:**
  - go soft or mute during calls
  - play only with headphones
  - quiet hours
  - per-app switches or mute
- **Shortcuts:** ⌃⌥⌘K pauses from anywhere; ⌃⌥⌘ with arrows changes the switch or volume.
- **Your own sounds:** import a folder of `down1.wav`, `up1.wav`, `space1.wav`… (WAV, AIFF, MP3, M4A, FLAC and CAF).
- **Stats:** daily key counts and your best words per minute, kept on your Mac.

## Build

You need macOS 13 or later and Rust.

```bash
./bundle.sh            # builds dist/Clanker.app
./bundle.sh --install  # builds and copies it to /Applications
```

To hear a switch without any UI:

```bash
cargo run --release -- --demo creme
```

To run the tests:

```bash
cargo test --release
```

On first launch, turn Clanker on in System Settings → Privacy & Security → Input Monitoring. Clanker only uses where a key is to pick a sound. It never records, stores or sends what you type.

### Keeping the permission across rebuilds

macOS ties Input Monitoring permission to the app's signature. If a code-signing identity named **Clanker Local Signing** is in your keychain, `bundle.sh` signs with it, so the permission survives rebuilds. Without it, builds are signed ad-hoc and macOS asks again after each one.

## Dock and menu bar

Clanker lives in the menu bar. While its window is open it also shows a Dock icon, which you can turn off in Settings → General. When the window is closed it goes back to being a menu bar app. That's what lets the live notch float over full-screen apps: macOS only allows that for menu bar apps. Open Clanker from Applications or Spotlight to bring the window back.

## Troubleshooting

- **A click sound when you touch the trackpad:** that's **Clicks** in the menu or Settings → Sound → Mouse clicks. Your trackpad's own physical click is macOS, not Clanker, and stays even with every haptic off.
- **Diagnostic log:** `~/Library/Logs/Clanker/clanker.log` records state changes such as the notch opening, overlays, haptics, settings and permission. It never records what you type.

## How it's built

All the logic is Rust:

- **Audio:** a real-time mixer on CoreAudio through `cpal`, with tone filters and a compressor.
- **Decoding:** `symphonia`.
- **Input:** a listen-only CoreGraphics event tap.
- **System:** AppKit calls through `objc2`.

The windows are HTML/CSS pages in `ui/`, rendered by WKWebView through `wry`. They live in `tao` windows, with a `tray-icon` menu bar item.

```
src/
  main.rs       event loop, windows, menus, notch and tray
  core.rs       key and mouse handling, rules, shortcuts, gamble mode
  audio/        decoder, sample banks, DSP and the mixer
  memes.rs      meme packs
  input.rs      global event tap
  system.rs     macOS integration
ui/             panel, settings, notch, mini keyboard, onboarding
assets/         switch samples, ambience loops, meme clips, logo
```

## License

The code is MIT licensed; see [LICENSE](LICENSE).

The meme clips in `assets/memes` come from myinstants.com and belong to their original creators. [assets/memes/SOURCES.md](assets/memes/SOURCES.md) lists where each one came from. They're included for fun in a free app and aren't covered by the MIT license.
