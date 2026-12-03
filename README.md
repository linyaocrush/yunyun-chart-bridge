<div align="center">

# YunYun Chart Bridge

[![简体中文](https://img.shields.io/badge/%E9%98%85%E8%AF%BB%E6%96%87%E6%A1%A3-%E7%AE%80%E4%BD%93%E4%B8%AD%E6%96%87-644CA1?style=for-the-badge)](README_CN.md)

**Convert osu!mania 4K beatmaps into custom songs for YunYun.**

![Platform: Windows](https://img.shields.io/badge/platform-Windows-2864B4?style=flat-square)
![Built with Rust](https://img.shields.io/badge/built%20with-Rust-B7410E?style=flat-square)
![Input: OSZ and OSU](https://img.shields.io/badge/input-.osz%20%2F%20.osu-644CA1?style=flat-square)

</div>

## What it does

- Import a standalone `.osu` beatmap or select multiple charts from an `.osz` archive for batch export.
- Preserve chords, BPM changes, time-signature changes, and holds that cross tempo changes.
- Let each chart use its suggested difficulty slot and displayed star rating, or override either setting independently. A positive time offset moves notes later.
- Package the chart, Ogg Vorbis audio, and available cover art for YunYunLoader.
- Start in the system display language when available, with English as the fallback. Switch languages using the menu at the top of the window.

## Quick start

1. Launch `yunyun-chart-bridge.exe`. To build it from the repository, follow [Build and test](#build-and-test).
2. Drop an `.osz` or `.osu` file into the window, click the file picker, or press <kbd>Ctrl</kbd> + <kbd>O</kbd>. Keep the audio and any referenced cover next to a standalone `.osu` file at the paths specified in the beatmap.
3. Select the charts to export and adjust the export settings as needed.
4. Export the selected charts and open the output directory from the app.

> **Audio requirements**
>
> Ogg Vorbis audio is copied directly. MP3 and other audio that needs conversion require FFmpeg with `libvorbis` support. Add FFmpeg to `PATH` or select `ffmpeg.exe` in the export settings. [Download FFmpeg](https://ffmpeg.org/download.html)

## Exported files

Exports go to `output` in the workspace by default. You can choose another directory inside the workspace. The workspace normally follows the executable's location. When running the build under `target/release`, the workspace is the repository root.

```text
output/
└── Song title/
    ├── song.json         # YunYunLoader manifest
    ├── Song title.json   # Chart referenced by the manifest
    ├── music.ogg         # Ogg Vorbis audio
    └── cover.jpg         # Optional cover art
```

Folder names are sanitized and a suffix may be added to resolve a collision. Use the entire exported song folder together with its manifest and assets.

## Build and test

On Windows, install the current stable Rust toolchain and the MSVC C++ build tools. Run these commands from the repository root in PowerShell. [Install Rust](https://rustup.rs/)

| Task | Command |
| --- | --- |
| Build and launch the GUI | `powershell -NoProfile -ExecutionPolicy Bypass -File .\run.ps1` |
| Build the release executable | `powershell -NoProfile -ExecutionPolicy Bypass -File .\run.ps1 -BuildOnly` |
| Run the default test suite | `powershell -NoProfile -ExecutionPolicy Bypass -File .\run.ps1 -Test` |

The release executable is written to `target/release/yunyun-chart-bridge.exe`. You can open a chart directly by passing its path as the first argument.

```powershell
.\target\release\yunyun-chart-bridge.exe "C:\Maps\Example.osz"
```

The build embeds every JSON language file in the executable, so the EXE can run on its own. To add a built-in language, copy `en.json` to `<language-tag>.json` in the repository's `locales` directory, translate the values, set `language.name`, and rebuild. [Language files](locales/)

To add a language or override existing translations without rebuilding, put the JSON file in an optional `locales` directory beside the EXE and restart the app. Keep placeholders such as `{count}` intact. Missing entries use the built-in text for that language when available, then English.

The default suite skips real MP3 transcoding. With FFmpeg and `libvorbis` available on `PATH`, run the transcoding test separately. You can also set `YUNYUN_TEST_FFMPEG` to the full executable path.

```powershell
$env:CARGO_HOME = Join-Path $PWD '.cargo-home'
$env:CARGO_TARGET_DIR = Join-Path $PWD 'target'
cargo test --locked --release converts_mp3_with_external_ffmpeg -- --ignored
```

## Project structure

| Layer | Responsibility |
| --- | --- |
| View | egui layout, dialogs, and user input. [Source](src/ui.rs) |
| ViewModel | Chart selection, export settings, and background job state. [Source](src/view_model.rs) |
| Model | Beatmap parsing, asset lookup, and YunYun package export. [Source](src/converter/) |

## License

YunYun Chart Bridge is licensed under Creative Commons Attribution-NonCommercial-ShareAlike 4.0 International. [Full license text](LICENSE)

## Acknowledgments

Thanks to EBro912 for creating the mod that makes custom charts playable in YunYun. [YunYunLoader](https://github.com/EBro912/YunYunLoader)
