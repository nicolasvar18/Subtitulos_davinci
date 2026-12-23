# AutoSubs patches to whisper-rs-sys 0.15.0 (vendored whisper.cpp 1.8.3)

## 1. No crash on very short DTW windows

One guard in `whisper.cpp/src/whisper.cpp`, inside
`whisper_exp_compute_token_level_timestamps_dtw`, right after the three
`WHISPER_ASSERT`s at the top of the function:

```c
if (n_frames/2 <= medfilt_width) {
    return;
}
```

whisper.cpp calls this function with
`n_frames = min(3000, seek_delta, seek_end - seek)` mel frames for the current
decode window. Inside, `n_audio_tokens = n_frames/2` becomes `ne[2]` of the
tensor passed to `median_filter`, which does
`WHISPER_ASSERT(filter_width < a->ne[2])`. On a decode window of ≤ 15 mel
frames (~0.15 s) the assert fires and the process aborts. AutoSubs enables DTW by default, so this
crashes real users on long files.

Skipping DTW in that window is safe: tokens default to `t_dtw = -1` and the
transcription engine treats `t_dtw < 0` as "no DTW anchor" and falls back to
whisper.cpp's native token timestamps (`t0`/`t1`) for that window.

Unguarded on whisper.cpp master as of 2026-10 (same assert in
`median_filter`, same `n_frames` formula at the call site).

## 2. Windows computers without a graphics driver

`vulkan-1.dll` comes with graphics drivers, not with Windows. A program linked to it
the usual way doesn't start without it: virtual machines, servers, remote desktops.
`.cargo/config.toml` makes the program load it on first use (`/DELAYLOAD`), and
`ggml_vk_instance_init` in `whisper.cpp/ggml/src/ggml-vulkan/ggml-vulkan.cpp` checks
that it is there. Without it, `ggml_backend_vk_reg` finds no Vulkan and Whisper runs on
the processor.

## 3. A build for other computers is never mixed with one for this computer

`build.rs` runs again when `GGML_NATIVE` or `GGML_CPU_ARM_ARCH` changes. Otherwise an
installer could carry a library made before with every instruction of the computer that
builds it, which ends with an error on an older one.

## 4. Shaders for the newest Vulkan SDK

`whisper.cpp/ggml/src/ggml-vulkan/vulkan-shaders/rte.glsl` can only be included once.
`copy_to_quant.comp` includes it by two ways, and the compiler of the Vulkan SDK 1.4.370
rejects the result: "RoundingModeRTE execution mode must not be specified multiple times".
The shaders come out the same as before.

## Removal

Delete this directory and the `[patch.crates-io] whisper-rs-sys` entry in
`AutoSubs-App/src-tauri/Cargo.toml` once whisper-rs-sys ships a whisper.cpp
that guards the median filter, unless patches 2 to 4 are still needed.
