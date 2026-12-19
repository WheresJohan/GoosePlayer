# Third-party notices

GoosePlayer links and carries the following third-party work. Nothing in it is
under the GPL alone.

The licence texts are in the `licenses` folder next to this file:

- `LGPL-2.1.txt`, `LGPL-3.0.txt`, `GPL-3.0.txt` (the LGPL 3 builds on it) and
  `MPL-2.0.txt` are the official texts.
- `ENGINE.txt` lists every library inside the two engine files, with its licence,
  source address and revision.
- `APP.txt` lists the Rust crates and web packages inside `gooseplayer.exe`.

The source code of mpv, FFmpeg, libmpv-wrapper and the other LGPL and MPL libraries of
the engine is next to the download of this version on
https://github.com/WheresJohan/GoosePlayer/releases, in the file whose name ends in
`engine-source.zip`.

## The engine

The player loads two DLLs from its `lib` folder. Both are unchanged.

- **libmpv-2.dll** is the mpv player as a library, with FFmpeg and other libraries
  built into the same file.
  - Licence: mpv is under the **LGPL 2.1 or later**. **FFmpeg** is under the **LGPL 3 or
    later** as it is built here, so the LGPL 3 applies to the file as a whole.
  - Origin: the LGPL build of 2026-12-05 by zhongfly,
    https://github.com/zhongfly/mpv-winbuild/actions/runs/47451245915, package
    `mpv-dev-lgpl-x86_64-20261205-git-fada47d158`. A later build of the same day has the
    same package name but is a different file. SHA-256 of the DLL in use:
    `92f94c0c9edd90836f4f57579a9b71684254de78f16a0798bfb0902907d31403`.
  - Source code of mpv:
    https://github.com/mpv-player/mpv/tree/fada47d1580c5a3dce64c19ddeb5393b1757cd24
  - Source code of FFmpeg:
    https://github.com/FFmpeg/FFmpeg/tree/c707d0ca3164d6abd6dca3df97304d6feef0faf4
  - Build recipe, with `compile-lgpl-libmpv.patch`:
    https://github.com/zhongfly/mpv-winbuild/tree/6084794020ed5f6042912b73729dc184f26e2747
  - The other libraries in the file are in `ENGINE.txt`.
  - You may replace this file in the `lib` folder of the installed player with your own
    compatible build.
- **libmpv-wrapper.dll** 0.1.1 is the small library between the player and libmpv.
  - Licence: **LGPL 2.1**.
  - Origin: https://github.com/nini22P/libmpv-wrapper/releases/tag/v0.1.1. SHA-256:
    `0d5adead5f175c55e0790a80924ec0a2636f72e3675c79a6d9d9568b2ed2384a`.
  - Source code:
    https://github.com/nini22P/libmpv-wrapper/tree/7b986564c051c6188ed187787481f6bc99ae8b5a
  - You may replace this file in the `lib` folder of the installed player with your own
    compatible build.
- **tauri-plugin-libmpv** 0.3.2 (MPL-2.0) — https://github.com/nini22P/tauri-plugin-libmpv
- **Microsoft Visual C++ runtime**, `vcruntime140.dll` 14.44.35211.0 (x64, from
  the Visual Studio 2022 Microsoft.VC143.CRT redistributable folder), installed next to
  `gooseplayer.exe` because `libmpv-wrapper.dll` needs it. It is redistributed unchanged
  under Microsoft's terms for Visual C++ redistributable files.
- **cacert.pem** in the `lib` folder is Mozilla's list of root certificates as of
  2026-12-03, unchanged from https://curl.se/docs/caextract.html, under the **MPL 2.0**.
  SHA-256: `e356a5219f234da64b8589947e3a6f1ed9fc0906358c8d354d804bf3c0ff2f12`.

## Shader files carried inside the exe and written to `<data folder>\shaders\`

All are MIT or Unlicense. Each file's SHA-256 is checked against the value in
`src-tauri/src/upscale.rs` before mpv is given the path.

### AMD FidelityFX Super Resolution 1.1 for mpv (preset `fsr`)

- `FSR.glsl`, 49,728 bytes, SHA-256 `9f178e6959025b4bf6cede2fab7c3bffd6c6893d1f0f445c0e0fb28def997442`
- Port by agyild: https://gist.github.com/agyild/82219c545228d70c5604f865ce0b0ce5 at revision
  `f69ed591614c72c75d1823d217aec5d743940183`
- Licence: **MIT**, Copyright (c) 2021-2024 Advanced Micro Devices, Inc. The MIT permission
  text is in the file's own header. Original: https://github.com/GPUOpen-Effects/FidelityFX-FSR
  (`license.txt` at v1.0.2).

### AMD FidelityFX Contrast Adaptive Sharpening 1.2 for mpv (preset `sharpen`)

- `CAS.glsl`, 7,120 bytes, SHA-256 `e57728f44280244f0f4ff8e83d75f565da0dd3172de08aa611206bb72cfc9119`
- Port by agyild: https://gist.github.com/agyild/bbb4e58298b2f86aa24da3032a0d2ee6 at revision
  `99d7dbeb02b2f03bdc1bbef3449a70a14db00fd6`
- Licence: **MIT**, Copyright (c) Advanced Micro Devices, Inc. Original:
  https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK (`LICENSE.txt` at v1.1.4).

### Anime4K v4.0.1, Mode A (Fast) (preset `anime4k`)

From https://github.com/bloc97/Anime4K at tag `v4.0.1` (commit `4029bf701ecaa15f163cdc49cffe5501c1acf410`).
The set and its order are the project's own `GLSL_Instructions.md`, "Mode A (Fast)":

| file | bytes | SHA-256 | licence |
| --- | --- | --- | --- |
| `Anime4K_Clamp_Highlights.glsl` | 2,795 | `a2a9bf7fbc1d75d09660ca2e701e4d7fb0cf5457b94da47e1825032fa2b3671a` | MIT |
| `Anime4K_Restore_CNN_M.glsl` | 35,916 | `67ea3ed26539e8de3b7d307688535d2ff17e8d147e11dda0247da7770dbecf41` | MIT |
| `Anime4K_Upscale_CNN_x2_M.glsl` | 37,685 | `716e02098a68f0d648761f2b96b4dd139e1cb09b174bb369fca3aa34328fff7e` | MIT |
| `Anime4K_AutoDownscalePre_x2.glsl` | 1,560 | `8c58291740146bd766a4d73f132775a797fe80f7d07919b5d767e27a5dc85656` | Unlicense |
| `Anime4K_AutoDownscalePre_x4.glsl` | 1,568 | `5af62d8cd844916dc1126613e13bad3beab195787f93a71200b47c6ec78f2e41` | Unlicense |
| `Anime4K_Upscale_CNN_x2_S.glsl` | 18,638 | `4c53ec2e287908f7ee7bcb266b0170421626d663576468b7d7dafc62962649a4` | MIT |

`Anime4K_AutoDownscalePre_*` carry the Unlicense (public domain). The rest carry MIT,
Copyright (c) 2019-2021 bloc97, with the permission text in each file's header.

## Phase 5 additions

- **roxmltree** 0.21.2 (MIT OR Apache-2.0) — https://github.com/RazrFalcon/roxmltree
  reads the DLNA device description and the DIDL-Lite answer. It is used with its
  default options, which refuse a document type definition (and with it any external
  entity) instead of expanding it.
- **tauri-plugin-updater** 2.14.1 (MIT OR Apache-2.0) —
  https://github.com/tauri-apps/plugins-workspace, the signed updater of H7. Its own
  dependencies (reqwest 0.13, minisign-verify, zip 9, infer, semver, time) carry
  MIT, Apache-2.0, BSD or ISC licences, and none is GPL.

## Artwork

- **TMDB logo** (`src/lib/assets/tmdb-logo.svg`, 2,065 bytes), downloaded on
  2026-12-07 from https://www.themoviedb.org/about/logos-attribution, "Primary short
  (blue)", used only for the attribution the TMDB API terms of use require. TMDB and
  the TMDB logo are trademarks of TiVo Platform Technologies LLC. GoosePlayer is not
  endorsed, certified or otherwise approved by TMDB.
