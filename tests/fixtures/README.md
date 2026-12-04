# Synthetic test assets

These fixtures are generated locally, contain no third-party song or artwork, and are used only by tests. They are not bundled with the application.

- `silence.ogg`: 250 ms of mono silence, 22,050 Hz, Ogg Vorbis.
- `cover.jpg`: a 16 × 16 solid-color JPEG.

To regenerate with an external FFmpeg, run from the repository root:

```powershell
ffmpeg -nostdin -hide_banner -v error -f lavfi -i anullsrc=r=22050:cl=mono -t 0.25 -c:a libvorbis -q:a 1 tests/fixtures/silence.ogg
ffmpeg -nostdin -hide_banner -v error -f lavfi -i color=c=navy:s=16x16 -frames:v 1 -update 1 tests/fixtures/cover.jpg
```

The regular test suite reads the checked-in files and does not require FFmpeg. The ignored integration tests use FFmpeg to transcode and decode real audio.
