# nova-dock

Custom screens for the **SteelSeries Arctis Nova Pro** base station OLED (128×64), written in Rust.
It talks to the dock directly over USB, so SteelSeries GG is not needed. It lives in the system tray and uses less than 1% of one CPU core.

![Clock, system, music, weather, timer and notification screens](docs/pages.png)

![The nine visualizer styles](docs/visualizers.gif)

*Rendered by the app itself, with sample data.*

## Download
Get **nova-dock-…-windows-x64.zip** from the [latest release](https://github.com/Tnhem/nova-dock/releases/latest), extract it anywhere and run `nova-dock.exe`. Keep the exe next to the `fonts` folder.

The exe isn't code-signed, so Windows SmartScreen may warn on first run (*More info → Run anyway*).

**Supported docks:** Arctis Nova Pro Wireless is tested. The wired Nova Pro and the Xbox versions use the same protocol and are recognised, but nobody has confirmed them yet. If you have one, please send a [device report](https://github.com/Tnhem/nova-dock/issues/new?template=device.yml).

## Pages
- **clock**: large time, the date, the headset battery and an optional seconds line
- **system**: CPU, GPU, RAM and VRAM with usage bars, clocks and temperatures, plus network speeds
- **music**: the current track with a progress bar, above a visualizer. Shows the position while paused
- **visualizer**: a full-screen visualizer
- **headset**: headset and spare battery
- **weather**: current conditions, high and low for a place you choose
- **timer**: a countdown that flashes when time is up

Turn pages on and off in Settings. While a media app is playing sound, nova-dock switches to **music** by itself; other sounds, such as chat pings, don't trigger it. Turning the volume knob shows the volume.

### Visualizer styles
**bars**, **segments** (LED meter), **mirror**, **mountain** (filled spectrum), **scope** (waveform), **waterfall** (spectrogram), **radial**, **warp** (starfield) and **dolphin** (a night sea that reacts to the beat). `auto` changes style with every track and every `visualizer_auto_seconds`.

## Screen sleep
To protect the OLED from burn-in, the screen goes blank after 10 minutes without keyboard or mouse, and while the PC is locked. Sound or a running timer keeps it on. Settings can change the time, dim the screen instead, or also sleep while the headset is off.

## Alerts
- **Low battery:** a warning when the headset drops to 25%, and again at 12%.
- **Windows notifications:** off by default. When on, new notifications (Discord, mail and so on) appear for a few seconds. Nothing is shown while the PC is locked or the screen is asleep.

## Tray and settings
- **Right-click** the icon for pages, the timer, visualizer styles, fonts and brightness, and to switch to the SteelSeries screen.
- **Double-click** it for the settings window, with a live preview of the dock.
- **Quit** gives the screen back to SteelSeries.

If something goes wrong, *Open log* in the tray menu opens `nova-dock.log`. It never contains song titles or notification text.

## Hotkeys
| Keys | Action |
|---|---|
| Ctrl+Alt+→ / ← | next / previous page |
| Ctrl+Alt+↑ | next visualizer style |
| Ctrl+Alt+↓ | switch between the SteelSeries screen and nova-dock |
| not set | start / pause the timer |

Change them in Settings. If another program already uses a combination, Settings says so.

## Fonts
Pick a font in the tray menu (*Font*), or in Settings. Each font is drawn at the size where it lands exactly on the pixel grid.

| Font | Notes |
|---|---|
| Pixel Operator | default |
| Minecraft (Monocraft) | Minecraft's 7 px letters |
| Minecraft large | ×2 |
| Press Start 2P | chunky arcade |
| Silkscreen | tiny caps |
| Unifont | also has Chinese, Japanese and Korean |

- Set *Big clock: Pixel* to draw the clock in the chosen font, scaled up 2–4× with crisp edges.
- Chinese, Japanese and Korean characters in song titles fall back to Unifont automatically.
- Font licences are in [`fonts/LICENSES.md`](fonts/LICENSES.md).

### Adding your own fonts
Drop a `.ttf` or `.otf` into `fonts/`; it shows up in the tray menu and in Settings within a few seconds. There are two ways to tell it the pixel size:
- **In the file name:** put `@` and the size before the extension, e.g. `My Font@12.ttf`. Underscores and dashes in the name become spaces in the menu.
- **In `fonts/fonts.json`**, which also lets you use a file more than once or pick the menu label:
  ```json
  [
    {"file": "Monocraft.ttf", "size": 27, "label": "Minecraft huge"},
    {"file": "MyFont.ttf", "size": 10, "name": "myfont", "label": "My font"}
  ]
  ```
  `name` (the value for `font` in `config.json`) and `label` are optional.

Use the size the font was designed for, or a whole multiple of it. That's usually given on the font's download page. Any other size lands between pixels and looks blurry or uneven on the 1-bit screen.

## System sensors
| Value | Where it comes from |
|---|---|
| CPU MHz | Windows performance counter (the *Speed* that Task Manager shows) |
| NVIDIA GPU | NVML, which comes with the driver |
| AMD and Intel GPU | the Windows sources behind Task Manager. Drivers that don't report clock or temperature leave them out |
| CPU temperature | HWiNFO or LibreHardwareMonitor, while one of them is running |

Nothing needs admin rights.

Windows itself can't read Ryzen or Intel core temperatures without a kernel driver, so the CPU temperature only shows up when one of these is running:
- **HWiNFO**, with *Shared Memory Support* turned on in its settings
- **LibreHardwareMonitor**, with *Options → Remote Web Server* turned on

## Privacy
nova-dock only goes online for the weather page. While that page is on and has a place set, it sends the place name and its coordinates to [Open-Meteo](https://open-meteo.com/) every 15 minutes. Weather data by Open-Meteo.com, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

## Config
Everything is stored in `config.json` next to `fonts/`, and changes apply while the app runs. If you edit it by hand and make a mistake, nova-dock keeps the last good settings and says what's wrong in Settings. The next change you make there repairs the file and keeps your version as `config.broken.json`.

- `pages`: the order of pages, from `clock`, `system`, `music`, `visualizer`, `headset`, `weather` and `timer`
- `rotate_seconds`: change page automatically (0 = off)
- `auto_music`: switch to the music page while a media app plays
- `music_progress`: the progress bar on the music page
- `brightness`: 1–10
- `sleep_minutes`: idle time before the screen sleeps (0 = never)
- `sleep_on_lock`, `sleep_headset_off`: also sleep while the PC is locked / the headset is off
- `sleep_mode`: `off` (blank) or `dim`
- `low_battery_warning`: warn when the headset battery is low
- `clock_24h`: 24-hour clock, otherwise AM/PM
- `clock_seconds_bar`: the line under the clock that fills up over each minute
- `clock_font`: `classic` (Bahnschrift) or `pixel` (the chosen font, scaled up)
- `font`: `pixel-operator`, `minecraft`, `minecraft-large`, `press-start`, `silkscreen`, `unifont`, or the name of a font you added
- `visualizer`: `auto` or a style name
- `visualizer_auto_seconds`: how often `auto` changes style
- `visualizer_peaks`: peak markers above the bars
- `audio_device`: part of the output device name to visualize (`""` = default output)
- `weather_location`: a place such as `Istanbul` or `Paris, Texas`
- `weather_fahrenheit`: °F instead of °C
- `timer_minutes`: length of the timer
- `notifications`, `notification_seconds`: show Windows notifications, and for how long
- `pixel_shift_minutes`: moves the picture by 1 px every N minutes against burn-in (0 = off)
- `hotkeys`: combinations such as `Ctrl+Alt+Right` or `F13` (`""` = none)

## Build from source
Needs Windows and a Rust toolchain.

```
cd rust
cargo test
cargo build --release
target\release\nova-dock.exe
```

- `--no-tray` runs in the terminal; Ctrl+C restores the SteelSeries screen.
- `--preview out.pgm` renders every page, font and style to an image, without the dock.
- The exe finds `config.json` and `fonts/` by walking up from its own folder, so a build uses the repository root. Set `NOVA_DOCK_HOME` to use another folder.

## Resource use
| | |
|---|---|
| Clock page | about 29 MB (5 MB private), under 1% of one core |
| System page | about 30 MB more on NVIDIA: the NVML library is loaded the first time the page is shown |
| Visualizer at 30 fps | a few % of one core |
| Settings window | its own process, only while open |

## How it works
The protocol comes from [JerwuQu/ggoled](https://github.com/JerwuQu/ggoled).
- **Drawing:** a HID *feature report* goes to interface 4, usage page `0xFFC0`. Its layout is `[0x06, 0x93, x, y, w, h, bitmap…]`, padded to 1024 bytes.
  - Each report holds at most 64 columns, so it takes two reports to fill the screen.
  - The bitmap is column-major. Each byte holds 8 vertical pixels, and the least significant bit is the top one.
- **Other commands:** `0x85 <1-10>` sets the brightness and `0x95` goes back to the stock UI. Both are sent as output reports.
- **Status:** the volume (`07 25`), battery (`07 b7`) and connection (`07 b5`) events arrive on usage page `0xFF00`. `06 b0` asks for the battery and connection state.
- **Keeping it light:** a frame identical to the last one is not sent. Static pages redraw twice a second. Only the animated pages run at 30 fps, and only while something is moving.
- **Audio:** captured with WASAPI loopback from the default output device, then a 4096-point FFT splits it into 64 log-spaced bands.

## License
[MIT](LICENSE). The fonts have their own licences, listed in [`fonts/LICENSES.md`](fonts/LICENSES.md).
