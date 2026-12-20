# LG Remote (lg-kumanda)

**[Türkçe](README.tr.md)** | English

A desktop remote control and live-TV viewer for **LG NetCast (2012–2013) Smart TVs**, for
**Linux and Windows**. It replaces the official *LG TV Remote* Android app, which LG has
discontinued and removed from app stores.

Written in Rust. Everything runs in a single window and no external player (mpv, VLC, …) is needed.
The interface is available in English and Turkish.

## Features

- **Automatic TV discovery**: finds LG TVs on your local network
- **Pairing**: pair once with the key shown on the TV screen; the app remembers it
- **Full remote**: power, input, Home, menus, arrows, OK/Back/Exit, volume, channels,
  number pad, color keys and media keys
- **Touchpad**: drag to move the TV pointer, click to select, scroll with the wheel
- **Text input**: type into the TV's search boxes with your computer keyboard
- **Channel list**: switch channels by clicking a list entry
- **Watch TV on your computer**: picture and sound play inside the app (the original app's
  "2nd TV" feature), with fullscreen support
- **Keyboard shortcuts** for the remote buttons

## Download

Ready-to-run builds are on the **[Releases](../../releases)** page:

| System | File | How to run |
|---|---|---|
| Windows 10/11 (64-bit) | `lg-kumanda-windows-x86_64.zip` | Extract the zip and run `lg-kumanda.exe` |
| Linux (64-bit) | `lg-kumanda-linux-x86_64.tar.gz` | Extract and run `./lg-kumanda` |

On Linux, run `./install.sh` from the extracted folder to add **LG Kumanda** (with its icon) to your
application menu. It installs for the current user only and does not need `sudo`.

Both builds are self-contained: FFmpeg is statically linked into the Linux binary and its DLLs
are included in the Windows zip.

> **Windows:** on first start, Windows Firewall may ask for network access. Allow it on
> *private networks*; the app needs it to find the TV and receive the live stream.

## Supported TVs

LG NetCast Smart TVs from 2012–2013, which are the models that worked with the original *LG TV
Remote* app (tested with a 42LA640S). webOS TVs (2014 and later) use a different protocol and are
not supported.

The live-TV feature only works on models where the original app supported it.

## Usage

1. Turn on the TV and make sure the computer and the TV are on the same network.
2. Start the app. It searches for the TV automatically. If nothing is found, type the TV's IP
   address into the box at the top.
3. Click **Show key on TV**, type the number that appears on the TV, and click **Pair**.
4. Use the remote on the right, or click **▶ Watch TV** at the bottom to watch the TV picture.

The pairing key is stored in the user config folder (`~/.config/lg-kumanda/config.json` on Linux,
`%APPDATA%\lg-kumanda\config.json` on Windows), so you only pair once. To switch TVs, click
**Change TV / re-pair**. The 🌐 button in the top-right corner switches the language.

### Keyboard shortcuts

| Key | Action |
|---|---|
| Arrow keys | Navigate |
| Enter | OK |
| Backspace | Back |
| Esc | Exit (leaves fullscreen when in fullscreen) |
| `+` / `−` | Volume up / down |
| M | Mute |
| Page Up / Page Down | Channel up / down |
| H | Home |
| 0–9 | Numbers |
| F / F11 / double-click video | Fullscreen |

### Command line

```bash
lg-kumanda --discover    # list LG TVs on the network
```

## Building from source

### Linux (Ubuntu / Debian)

```bash
sudo apt install cargo libclang-dev pkg-config \
  libavcodec-dev libavformat-dev libavutil-dev libswscale-dev
cargo build --release
```

The binary is `target/release/lg-kumanda`. Audio goes through PulseAudio / PipeWire, with ALSA as a
fallback.

### Windows

You need Rust (MSVC toolchain), LLVM (for `libclang`) and an FFmpeg 8 *shared* build with headers
and import libraries (for example from [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds)).

```powershell
$env:FFMPEG_DIR = "C:\path\to\ffmpeg-n8.x-win64-lgpl-shared"
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
cargo build --release
```

Copy the FFmpeg `bin\*.dll` files next to `lg-kumanda.exe`.

See [`.github/workflows/release.yml`](.github/workflows/release.yml) for the exact steps used
to build the releases.

## How it works

The app speaks the same local-network protocol as the original Android app
(`com.lge.tv.remoteapps`, version 5.4). It only talks to the TV on your local network and never
connects to the internet or to LG servers.

| Task | Protocol |
|---|---|
| Discovery | UDP broadcast to port 9740. Packet: `[crc32][version=1][length][MAC]["_lg_roap"]["Android"]` (big-endian). The TV replies with its model name and MAC |
| Show pairing key | `POST :8080/roap/api/auth` with `<auth><type>AuthKeyReq</type></auth>` |
| Pair | `<auth><type>AuthReq</type><value>KEY</value></auth>`; the reply contains a `<session>` |
| Key press | `POST /roap/api/command` with `<command><name>HandleKeyInput</name><value>CODE</value></command>` |
| Pointer, click, wheel | `HandleTouchMove` (x, y), `HandleTouchClick` and `HandleTouchWheel` (up/down) commands |
| Text | `POST /roap/api/event` with `<event><name>TextEdited</name><state>EditEnd</state><value>…</value></event>` |
| Read data | `GET /roap/api/data?target=cur_channel`, `channel_list`, `caps` or `securedKey` |
| Change channel | `HandleChannelChange` (major, minor, sourceIndex, physicalNum) |

### Live TV

1. The app reads `securedKey` from the TV and XORs it with a fixed mask
   (`5aa1f411955f104a32297455fafd3718`) to get a 16-byte AES-128 key.
2. It sends a `2ndTVStreaming` command (`value=start`, `duration=3000`, `fileNum=2`).
3. While the stream is running, it sends a `2ndTVState` / `alive` event every 2 seconds.
4. The TV serves an AES-128 encrypted HLS stream at `http://TV:8060/index.m3u8`.
5. The app routes the playlist through a small built-in server that supplies the decryption key.
   Video and audio are then decoded with FFmpeg and shown in the window.

### Source layout

| File | Contents |
|---|---|
| `src/main.rs` | User interface (egui) and the background worker |
| `src/roap.rs` | TV protocol layer and key codes |
| `src/discovery.rs` | TV discovery |
| `src/stream.rs` | Live TV: key server, HLS decoding, audio/video timing |
| `src/audio.rs` | Linux audio output (PulseAudio/PipeWire or ALSA) |
| `src/audio_windows.rs` | Windows audio output (WASAPI) |
| `src/i18n.rs` | English / Turkish texts |
| `assets/make_icon.py` | Generates the app icon (`icon.png`, `icon.ico`) |

## Troubleshooting

- **TV not found:** make sure the TV is on and on the same network as the computer. You can look
  up the TV's IP address in its network settings and type it in. On Windows, check that the app is
  allowed through the firewall.
- **Pairing fails:** if the TV has a setting such as *Network → LG Apps / Smartphone Remote*, make
  sure it is turned on.
- **Live TV does not start:** run the app from a terminal and check its messages. If the model does
  not support streaming, you will see a "no index.m3u8" error.

## License

[MIT](LICENSE).

The Windows release bundles FFmpeg DLLs, which are licensed under the LGPL; the Linux release
statically links an LGPL build of FFmpeg ([ffmpeg.org](https://ffmpeg.org)). The embedded
symbol font (Noto Sans Symbols 2) is licensed under the SIL Open Font License 1.1; see
`assets/FONT-LICENSE.txt`.

## Disclaimer

This project is not affiliated with or endorsed by LG Electronics. "LG" is a trademark of LG
Electronics. The app was written so that discontinued devices keep working with current computers.
It does not contain any code, images or files from the original app.
