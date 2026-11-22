# PixelFerry third-party components

Dependency versions and source checksums are recorded in Cargo.lock. Distributions carry applicable notices for those crates and Skia.

- GPUI: Apache-2.0, published as the gpui-pre family used by GPUI Kit. https://github.com/zed-industries/zed
- GPUI Kit: Apache-2.0, including GPUI Base and GPUI Component. https://github.com/longbridge/gpui-kit
- Lucide: ISC and MIT for the bundled icon assets. See licenses/gpui-kit-assets-0.10.0/LICENSE-LUCIDE.
- rust-skia: MIT. https://github.com/rust-skia/rust-skia
- Skia: BSD-3-Clause and bundled component notices. https://skia.org/
- The build scripts namespace Skia's ICU C symbols with pixelferry_ using LLVM tools to avoid collisions with Windows globalization imports. See scripts/namespace-icu.ps1.
- The Microsoft Visual C++ runtime DLLs are distributed app-local. https://learn.microsoft.com/cpp/windows/redistributing-visual-cpp-files
- FFmpeg/ffprobe: https://ffmpeg.org/. Keep tools/FFmpeg-license.txt and tools/FFmpeg-sha256.txt. The supplied Gyan build enables GPLv3. Provide corresponding source for the exact binary build when publicly redistributing it. https://www.gyan.dev/ffmpeg/builds/
- MSI Afterburner shared memory is read through Windows read-only file mappings. No MSI binaries are redistributed.

Windows system APIs provide HID, power notifications, named pipes and DPAPI.
