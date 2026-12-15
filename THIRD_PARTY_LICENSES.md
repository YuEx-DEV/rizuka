# Lisensi Pihak Ketiga (Third-Party Licenses)

Rizuka menggunakan aset terbuka dan library Rust open-source berikut untuk target Windows 64-bit (`x86_64-pc-windows-msvc`). Seluruh komponen telah diperiksa kompatibel dengan lisensi **MIT** (tidak ada library GPL-only/AGPL atau aset non-komersial).

> Untuk library dengan lisensi ganda (seperti `Apache-2.0 OR GPL-2.0-only` atau `MIT OR Apache-2.0 OR LGPL-2.1-or-later`), Rizuka menggunakannya di bawah opsi **MIT** atau **Apache-2.0**.

## 1. Font & Aset Bawaan

| Komponen | Lokasi | Pembuat | Lisensi | Sumber |
|---|---|---|---|---|
| Geist Regular (`Geist-Regular.ttf`) | `assets/fonts/Geist-Regular.ttf` | The Geist Project Authors (Vercel) | SIL Open Font License 1.1 (`assets/fonts/OFL.txt`) | https://github.com/vercel/geist-font |
| Contoh Suara Soundboard (6 berkas WAV) | `assets/sounds/*.wav` | Rizu / Yuuka (sintesis terprogram) | CC0 1.0 Universal (Public Domain) (`assets/sounds/CREDITS.md`) | Bawaan repositori |

## 2. Library Rust (210 Crate)

| Crate | Versi | Lisensi | Repositori |
|---|---|---|---|
| `accesskit` | `0.25.2` | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit |
| `adler2` | `2.0.1` | 0BSD OR MIT OR Apache-2.0 | https://github.com/oyvindln/adler2 |
| `ahash` | `0.8.15` | MIT OR Apache-2.0 | https://github.com/tkaitchuck/ahash |
| `anymap3` | `1.1.0` | BlueOak-1.0.0 OR MIT OR Apache-2.0 | https://github.com/reivilibre/anymap3 |
| `arboard` | `3.7.0` | MIT OR Apache-2.0 | https://github.com/1Password/arboard |
| `array-init` | `2.1.0` | MIT OR Apache-2.0 | https://github.com/Manishearth/array-init/ |
| `arrayvec` | `0.7.9` | MIT OR Apache-2.0 | https://github.com/bluss/arrayvec |
| `audioadapter` | `5.0.0` | MIT OR Apache-2.0 | https://github.com/HEnquist/audioadapter-rs |
| `audioadapter-buffers` | `5.2.0` | MIT OR Apache-2.0 | https://github.com/HEnquist/audioadapter-buffers-rs |
| `audioadapter-sample` | `5.2.0` | MIT OR Apache-2.0 | https://github.com/HEnquist/audioadapter-sample-rs |
| `audio-codec-algorithms` | `0.8.1` | 0BSD OR Apache-2.0 | https://github.com/karip/audio-codec-algorithms |
| `autocfg` | `1.5.1` | Apache-2.0 OR MIT | https://github.com/cuviper/autocfg |
| `bitflags` | `2.13.2` | MIT OR Apache-2.0 | https://github.com/bitflags/bitflags |
| `bytemuck` | `1.25.2` | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck |
| `bytemuck_derive` | `1.12.1` | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck |
| `byteorder-lite` | `0.1.0` | Unlicense OR MIT | https://github.com/image-rs/byteorder-lite |
| `cfg_aliases` | `0.2.2` | MIT | https://github.com/katharostech/cfg_aliases |
| `cfg-if` | `1.0.5` | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if |
| `clipboard-win` | `5.4.3` | BSL-1.0 | https://github.com/DoumanAsh/clipboard-win |
| `color` | `0.3.3` | Apache-2.0 OR MIT | https://github.com/linebender/color |
| `crc32fast` | `1.5.6` | MIT OR Apache-2.0 | https://github.com/srijs/rust-crc32fast |
| `crossbeam-channel` | `0.5.17` | MIT OR Apache-2.0 | https://github.com/crossbeam-rs/crossbeam |
| `crossbeam-utils` | `0.8.23` | MIT OR Apache-2.0 | https://github.com/crossbeam-rs/crossbeam |
| `cursor-icon` | `1.2.0` | MIT OR Apache-2.0 OR Zlib | https://github.com/rust-windowing/cursor-icon |
| `dirs` | `7.0.0` | MIT OR Apache-2.0 | https://codeberg.org/dirs/dirs-rs |
| `dirs-sys` | `0.5.0` | MIT OR Apache-2.0 | https://github.com/dirs-dev/dirs-sys-rs |
| `displaydoc` | `0.2.7` | MIT OR Apache-2.0 | https://github.com/yaahc/displaydoc |
| `document-features` | `0.2.12` | MIT OR Apache-2.0 | https://github.com/slint-ui/document-features |
| `dpi` | `0.1.2` | Apache-2.0 AND MIT | https://github.com/rust-windowing/winit |
| `easyfft` | `0.4.2` | MIT OR Apache-2.0 | https://github.com/WalterSmuts/easyfft |
| `ecolor` | `0.38.0` | MIT OR Apache-2.0 | https://github.com/emilk/egui |
| `eframe` | `0.38.0` | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/eframe |
| `egui` | `0.38.0` | MIT OR Apache-2.0 | https://github.com/emilk/egui |
| `egui_glow` | `0.38.0` | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/egui_glow |
| `egui-winit` | `0.38.0` | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/egui-winit |
| `either` | `1.19.0` | MIT OR Apache-2.0 | https://github.com/rayon-rs/either |
| `emath` | `0.38.0` | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/emath |
| `epaint` | `0.38.0` | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/epaint |
| `equivalent` | `1.0.3` | Apache-2.0 OR MIT | https://github.com/indexmap-rs/equivalent |
| `error-code` | `3.4.0` | BSL-1.0 | https://github.com/DoumanAsh/error-code |
| `euclid` | `0.22.14` | MIT OR Apache-2.0 | https://github.com/servo/euclid |
| `extended` | `0.1.0` | MIT | https://github.com/depp/extended-rs |
| `fax` | `0.2.7` | MIT | https://github.com/pdf-rs/fax |
| `fdeflate` | `0.3.7` | MIT OR Apache-2.0 | https://github.com/image-rs/fdeflate |
| `fearless_simd` | `1.3.0` | Apache-2.0 OR MIT | https://github.com/linebender/fearless_simd |
| `fearless_simd_macros` | `0.1.0` | Apache-2.0 OR MIT | https://github.com/linebender/fearless_simd |
| `flate2` | `1.1.11` | MIT OR Apache-2.0 | https://github.com/rust-lang/flate2-rs |
| `foldhash` | `0.2.0` | Zlib | https://github.com/orlp/foldhash |
| `font-types` | `0.12.7` | MIT OR Apache-2.0 | https://github.com/googlefonts/fontations |
| `form_urlencoded` | `1.2.3` | MIT OR Apache-2.0 | https://github.com/servo/rust-url |
| `generic_singleton` | `0.5.3` | MIT OR Apache-2.0 | https://github.com/WalterSmuts/generic_singleton |
| `gl_generator` | `0.14.0` | Apache-2.0 | https://github.com/brendanzab/gl-rs/ |
| `glifo` | `0.5.0` | Apache-2.0 OR MIT | https://github.com/linebender/vello |
| `global-hotkey` | `0.10.0` | Apache-2.0 OR MIT | https://github.com/tauri-apps/global-hotkey |
| `glow` | `0.17.0` | MIT OR Apache-2.0 OR Zlib | https://github.com/grovesNL/glow |
| `glutin` | `0.32.3` | Apache-2.0 | https://github.com/rust-windowing/glutin |
| `glutin_egl_sys` | `0.7.1` | Apache-2.0 | https://github.com/rust-windowing/glutin |
| `glutin_wgl_sys` | `0.6.1` | Apache-2.0 | https://github.com/rust-windowing/glutin |
| `glutin-winit` | `0.5.0` | MIT | https://github.com/rust-windowing/glutin |
| `guillotiere` | `0.7.0` | MIT/Apache-2.0 | https://github.com/nical/guillotiere |
| `half` | `2.7.1` | MIT OR Apache-2.0 | https://github.com/VoidStarKat/half-rs |
| `harfrust` | `0.15.0` | MIT | https://github.com/harfbuzz/harfrust |
| `hashbrown` | `0.17.2` | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| `icu_collections` | `2.4.0` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `icu_locale_core` | `2.4.0` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `icu_normalizer` | `2.4.0` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `icu_normalizer_data` | `2.4.0` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `icu_properties` | `2.4.0` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `icu_properties_data` | `2.4.0` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `icu_provider` | `2.4.0` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `idna` | `1.1.0` | MIT OR Apache-2.0 | https://github.com/servo/rust-url/ |
| `idna_adapter` | `1.2.2` | Apache-2.0 OR MIT | https://github.com/hsivonen/idna_adapter |
| `image` | `0.25.10` | MIT OR Apache-2.0 | https://github.com/image-rs/image |
| `indexmap` | `2.14.2` | Apache-2.0 OR MIT | https://github.com/indexmap-rs/indexmap |
| `itertools` | `0.15.0` | MIT OR Apache-2.0 | https://github.com/rust-itertools/itertools |
| `keyboard-types` | `0.8.3` | MIT OR Apache-2.0 | https://github.com/rust-windowing/keyboard-types |
| `khronos_api` | `3.1.0` | Apache-2.0 | https://github.com/brendanzab/gl-rs/ |
| `kurbo` | `0.13.1` | Apache-2.0 OR MIT | https://github.com/linebender/kurbo |
| `lazy_static` | `1.5.1` | MIT OR Apache-2.0 | https://github.com/rust-lang-nursery/lazy-static.rs |
| `libloading` | `0.8.9` | ISC | https://github.com/nagisa/rust_libloading/ |
| `linebender_resource_handle` | `0.1.1` | Apache-2.0 OR MIT | https://github.com/linebender/raw_resource_handle |
| `litemap` | `0.8.3` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `litrs` | `1.1.0` | MIT OR Apache-2.0 | https://github.com/LukasKalbertodt/litrs |
| `lock_api` | `0.4.14` | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| `log` | `0.4.35` | MIT OR Apache-2.0 | https://github.com/rust-lang/log |
| `memchr` | `2.8.3` | Unlicense OR MIT | https://github.com/BurntSushi/memchr |
| `miniz_oxide` | `0.8.9` | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| `miniz_oxide` | `0.9.1` | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| `moxcms` | `0.8.1` | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/moxcms.git |
| `muda` | `0.22.0` | Apache-2.0 OR MIT | https://github.com/tauri-apps/muda |
| `nnnoiseless` | `0.5.2` | BSD-3-Clause | https://github.com/jneem/nnnoiseless |
| `nohash-hasher` | `0.2.0` | Apache-2.0 OR MIT | https://github.com/paritytech/nohash-hasher |
| `num-complex` | `0.4.6` | MIT OR Apache-2.0 | https://github.com/rust-num/num-complex |
| `num-integer` | `0.1.47` | MIT OR Apache-2.0 | https://github.com/rust-num/num-integer |
| `num-traits` | `0.2.19` | MIT OR Apache-2.0 | https://github.com/rust-num/num-traits |
| `once_cell` | `1.21.4` | MIT OR Apache-2.0 | https://github.com/matklad/once_cell |
| `option-ext` | `0.2.0` | MPL-2.0 | https://github.com/soc/option-ext.git |
| `parking_lot` | `0.12.5` | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| `parking_lot_core` | `0.9.12` | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| `peniko` | `0.6.1` | Apache-2.0 OR MIT | https://github.com/linebender/peniko |
| `percent-encoding` | `2.3.2` | MIT OR Apache-2.0 | https://github.com/servo/rust-url/ |
| `pin-project-lite` | `0.2.18` | Apache-2.0 OR MIT | https://github.com/taiki-e/pin-project-lite |
| `png` | `0.18.1` | MIT OR Apache-2.0 | https://github.com/image-rs/image-png |
| `polycool` | `0.4.0` | MIT OR Apache-2.0 | https://github.com/linebender/kurbo |
| `potential_utf` | `0.1.6` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `primal-check` | `0.3.4` | MIT OR Apache-2.0 | https://github.com/huonw/primal |
| `proc-macro2` | `1.0.107` | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 |
| `profiling` | `1.0.18` | MIT OR Apache-2.0 | https://github.com/aclysma/profiling |
| `pxfm` | `0.1.30` | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/pxfm |
| `quick-error` | `2.0.1` | MIT/Apache-2.0 | http://github.com/tailhook/quick-error |
| `quote` | `1.0.47` | MIT OR Apache-2.0 | https://github.com/dtolnay/quote |
| `raw-window-handle` | `0.6.2` | MIT OR Apache-2.0 OR Zlib | https://github.com/rust-windowing/raw-window-handle |
| `read-fonts` | `0.46.0` | MIT OR Apache-2.0 | https://github.com/googlefonts/fontations |
| `realfft` | `3.5.1` | MIT | https://github.com/HEnquist/realfft |
| `regex-lite` | `0.1.9` | MIT OR Apache-2.0 | https://github.com/rust-lang/regex |
| `rfd` | `0.18.0` | MIT | https://github.com/PolyMeilex/rfd |
| `rtrb` | `0.4.1` | MIT OR Apache-2.0 | https://github.com/mgeier/rtrb |
| `rubato` | `5.1.0` | MIT OR Apache-2.0 | https://github.com/HEnquist/rubato |
| `rustfft` | `6.4.1` | MIT OR Apache-2.0 | https://github.com/ejmahler/RustFFT |
| `scopeguard` | `1.2.0` | MIT OR Apache-2.0 | https://github.com/bluss/scopeguard |
| `self_cell` | `1.3.0` | Apache-2.0 OR GPL-2.0-only | https://github.com/Voultapher/self_cell |
| `serde` | `1.0.229` | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| `serde_core` | `1.0.229` | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| `serde_derive` | `1.0.229` | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| `serde_spanned` | `1.1.3` | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| `simd-adler32` | `0.3.10` | MIT | https://github.com/mcountryman/simd-adler32 |
| `skrifa` | `0.49.0` | MIT OR Apache-2.0 | https://github.com/googlefonts/fontations |
| `smallvec` | `1.16.6` | MIT OR Apache-2.0 | https://github.com/smallvec/smallvec |
| `smol_str` | `0.2.2` | MIT OR Apache-2.0 | https://github.com/rust-analyzer/smol_str |
| `stable_deref_trait` | `1.2.1` | MIT OR Apache-2.0 | https://github.com/storyyeller/stable_deref_trait |
| `static_assertions` | `1.1.0` | MIT OR Apache-2.0 | https://github.com/nvzqz/static-assertions-rs |
| `strength_reduce` | `0.2.4` | MIT OR Apache-2.0 | http://github.com/ejmahler/strength_reduce |
| `symphonia` | `0.6.1` | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| `symphonia-bundle-flac` | `0.6.1` | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| `symphonia-bundle-mp3` | `0.6.1` | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| `symphonia-codec-adpcm` | `0.6.1` | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| `symphonia-codec-pcm` | `0.6.1` | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| `symphonia-codec-vorbis` | `0.6.1` | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| `symphonia-common` | `0.6.1` | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| `symphonia-core` | `0.6.1` | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| `symphonia-format-ogg` | `0.6.1` | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| `symphonia-format-riff` | `0.6.1` | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| `symphonia-metadata` | `0.6.1` | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| `syn` | `2.0.119` | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| `syn` | `3.0.10` | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| `synstructure` | `0.14.0` | MIT | https://github.com/mystor/synstructure |
| `thiserror` | `2.0.21` | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| `thiserror-impl` | `2.0.21` | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| `tiff` | `0.11.3` | MIT | https://github.com/image-rs/image-tiff |
| `tinystr` | `0.8.5` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `toml` | `1.2.3+spec-1.1.0` | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| `toml_datetime` | `1.1.3+spec-1.1.0` | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| `toml_parser` | `1.1.7+spec-1.1.0` | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| `toml_writer` | `1.2.0+spec-1.1.0` | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| `tracing` | `0.1.44` | MIT | https://github.com/tokio-rs/tracing |
| `tracing-core` | `0.1.36` | MIT | https://github.com/tokio-rs/tracing |
| `transpose` | `0.2.3` | MIT OR Apache-2.0 | https://github.com/ejmahler/transpose |
| `tray-icon` | `0.27.0` | MIT OR Apache-2.0 | https://github.com/tauri-apps/tray-icon |
| `unicode-general-category` | `1.1.0` | Apache-2.0 | https://github.com/yeslogic/unicode-general-category |
| `unicode-ident` | `1.0.27` | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident |
| `unicode-properties` | `0.1.5` | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/unicode-rs/unicode-properties |
| `unicode-segmentation` | `1.13.3` | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-segmentation |
| `url` | `2.5.9` | MIT OR Apache-2.0 | https://github.com/servo/rust-url |
| `utf_types` | `1.0.0` | Apache-2.0 OR MIT | https://github.com/hsivonen/utf_types |
| `utf8_iter` | `1.1.0` | Apache-2.0 OR MIT | https://github.com/hsivonen/utf8_iter |
| `uuid` | `1.29.3` | Apache-2.0 OR MIT | https://github.com/uuid-rs/uuid |
| `vello_common` | `0.4.0` | Apache-2.0 OR MIT | https://github.com/linebender/vello |
| `vello_cpu` | `0.4.0` | Apache-2.0 OR MIT | https://github.com/linebender/vello |
| `version_check` | `0.9.5` | MIT/Apache-2.0 | https://github.com/SergioBenitez/version_check |
| `visibility` | `0.1.1` | Zlib OR MIT OR Apache-2.0 | https://github.com/danielhenrymantilla/visibility.rs |
| `wasapi` | `0.28.0` | MIT | https://github.com/HEnquist/wasapi-rs |
| `webbrowser` | `1.2.8` | MIT OR Apache-2.0 | https://github.com/amodm/webbrowser-rs |
| `web-time` | `1.1.0` | MIT OR Apache-2.0 | https://github.com/daxpedda/web-time |
| `weezl` | `0.1.12` | MIT OR Apache-2.0 | https://github.com/image-rs/weezl |
| `windowfunctions` | `0.1.1` | MIT | https://github.com/HEnquist/windowfunctions-rs |
| `windows` | `0.62.2` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows_x86_64_msvc` | `0.52.6` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-collections` | `0.3.2` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-core` | `0.62.2` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-future` | `0.3.2` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-implement` | `0.60.2` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-interface` | `0.59.3` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-link` | `0.101.0` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-link` | `0.2.1` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-numerics` | `0.3.1` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-result` | `0.4.1` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-strings` | `0.5.1` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-sys` | `0.101.0` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-sys` | `0.52.0` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-sys` | `0.59.0` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-sys` | `0.61.2` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-targets` | `0.52.6` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-threading` | `0.2.1` | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `winit` | `0.30.13` | Apache-2.0 | https://github.com/rust-windowing/winit |
| `winnow` | `1.0.5` | MIT | https://github.com/winnow-rs/winnow |
| `winresource` | `0.1.34` | MIT | https://github.com/BenjaminRi/winresource |
| `writeable` | `0.6.4` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `xml-rs` | `0.8.29` | MIT | https://github.com/kornelski/xml-rs |
| `yoke` | `0.8.4` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `yoke-derive` | `0.8.4` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `zerocopy` | `0.8.66` | BSD-2-Clause OR Apache-2.0 OR MIT | https://github.com/google/zerocopy |
| `zerocopy-derive` | `0.8.66` | BSD-2-Clause OR Apache-2.0 OR MIT | https://github.com/google/zerocopy |
| `zerofrom` | `0.1.8` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `zerofrom-derive` | `0.1.8` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `zerotrie` | `0.2.5` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `zerovec` | `0.11.9` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `zerovec-derive` | `0.11.7` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `zlib-rs` | `0.6.9` | Zlib | https://github.com/trifectatechfoundation/zlib-rs |
| `zune-core` | `0.5.4` | MIT OR Apache-2.0 OR Zlib | https://github.com/etemesi254/zune-image |
| `zune-jpeg` | `0.5.15` | MIT OR Apache-2.0 OR Zlib | https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg |
