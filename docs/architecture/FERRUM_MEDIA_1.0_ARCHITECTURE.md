# Ferrum Media — спецификация независимого аналога FFmpeg 1.0

**Рабочее название:** Ferrum Media (условное, не зарегистрированное торговое имя).  
**Версия документа:** 1.0-DESIGN · 22.12.2026.  
**Статус продукта:** PLANNED. Это предложенная архитектура разработки, не готовая библиотека. Ни одного шлюза реализации/квалификации не пройдено.  
**Метод:** шесть профильных агентов GPT-6.2-Astra: ядро, кодеки/DSP, I/O/контейнеры/протоколы, фильтры/GPU, CLI/SDK, инженерная приёмка. Результаты согласованы в одном документе.  
**Эталон:** FFmpeg 9.1 «Gauss», выпуск от 20.11.2026 ([официальный релиз](https://ffmpeg.org/download.html)). R00 фиксирует точный исходный архив, SHA и конфигурации, поскольку документация на сайте обновляется независимо от релиза.

## 1. Миссия и определение полноценного переноса

Создать самостоятельную расширяемую мультимедийную платформу преимущественно на Rust, которая независимо от FFmpeg исполняет полный спектр его операций: исследование, воспроизведение, запись, трансляцию, упаковку, перекодирование, фильтрацию аудио/видео, обработку субтитров и метаданных. Она должна быть пригодна как для CLI, так и для встраивания в приложения и игровые движки.

**Не принимается за перенос:** ffmpeg-next, ffmpeg-sys, GStreamer как замещающее ядро, скрытый вызов ffmpeg.exe, транслирование команд в оригинальный FFmpeg, общий «универсальный» крейт без реализации, фиктивные PASS. FFmpeg разрешён только как внешний эталон в тестовой инфраструктуре, отсутствующий в поставляемом продукте.

Четыре независимых обязательства:
- ARCH: покрыть все семь подсистем библиотек FFmpeg 9.1, включая утилиты и устройства.
- FULL: поведенческий паритет каждой обязательной возможности зафиксированного профиля reference — отдельно encode/decode, mux/demux, parser/BSF, filter, protocol, device, варианты, настройки, архитектуры, ошибки.
- CLI: реализация поведения утилит ffmpeg, ffprobe, ffplay в документированном диапазоне зафиксированной версии.
- SDK: самостоятельный стабильный Rust API, версионированный собственный C ABI, мобильные обёртки. Совместимость с бинарным ABI libav* **отдельная** цель: архитектурная эквивалентность не означает, что существующий ELF/DLL-клиент запустится с новыми библиотеками. Профиль LIBAV-ABI может называться совместимым только при доказанном ABI-паритете.

**Граница Pure Rust:** парсеры, применимые CPU-кодеки, DSP, фильтры, планировщик, I/O и платформенно-независимое ядро реализуются Rust-кодом. Допускаются узкие проверяемые Rust FFI-адаптеры для системного I/O, устройств, драйверов GPU, платформенных аппаратных кодеков. Они явно обозначаются в реестре. Дополнительные внешние кодеки/либы допускаются лишь в отдельном optional-профиле после решения ADR и проверки лицензий; не засчитываются как native-rust и не закрывают CPU pure-Rust строку. Не следует обещать полное отсутствие драйверов и системного C/C++ на ОС.

Поддержать Windows (MSVC), Linux (glibc), macOS на x86_64/arm64 где доступно; Android arm64 и iOS arm64 как библиотеки SDK с аналогичным ядром и платформенными backend. Дополнительные платформы, 32-битные архитектуры, musl и wasm — отдельные строки относительной поддержки. Фиксировать полный каталог оригинала, даже если на платформе отсутствует устройство. «N/A» требует доказуемой неприменимости, а не отсутствия реализации. Функции, ограниченные лицензией или неизвестной патентной ситуацией, остаются BLOCKED для соответствующей поставки, не исчезают из знаменателя. Не называем ранние версии полным переносом; профиль Core/Desktop может выйти раньше как явно ограниченный продукт.

## 2. Сопоставление архитектуры

FFmpeg включает три программы и семь основных библиотек ([перечень проекта](https://ffmpeg.org/about.html), [документация](https://ffmpeg.org/documentation.html)); переносим функциональное назначение, а не копируем внутреннюю C-структуру.

| Эталон | Rust-подсистема | Ответственность |
| --- | --- | --- |
| libavutil | fm-core, fm-util, fm-dsp, fm-hw-core | время, типы, память, metadata, математика, transforms, CPU features, HW abstractions |
| libavcodec | fm-codec, fm-parser, fm-bsf, codecs/* | encode, decode, parsers, packet transforms, profiles |
| libavformat | fm-io, fm-format, fm-protocol, formats/*, protocols/* | ввод/вывод, probe, demux/mux, транспорт, metadata/index |
| libavfilter | fm-filter, fm-graph, filters/* | обработка frame-графа, анализ, sources/sinks, framesync |
| libavdevice | fm-device, devices/* | захват и вывод через системные устройства |
| libswscale | fm-scale, fm-color, fm-dsp | scaling, pixel/color conversion, dithering |
| libswresample | fm-resample, fm-dsp | audio rate/layout/sample conversion, remix, drift |
| ffmpeg | fm-cli → rffmpeg | команды преобразования и работы с потоками |
| ffprobe | fm-probe → rffprobe | структурированный анализ файлов и потоков |
| ffplay | fm-player → rffplay | воспроизведение, clocks, seek, output |

Не создавать параллельные packet/frame/registry/graph в отдельных утилитах. Все внешние интерфейсы запускают одну платформу.

## 3. Cargo Workspace и зависимости

```text
ferrum-media/
  Cargo.toml / Cargo.lock / rust-toolchain.toml
  crates/
    fm-core/             # IDs, Packet, Frame, time, flags, metadata, Error
    fm-util/             # битовые операции, hash, checked byte readers, pool
    fm-dsp/              # scalar kernels, SIMD dispatch, FFT/DCT/MDCT
    fm-io/               # Source, Sink, bounded buffers, cancel, seek
    fm-codec/            # codec SPI, descriptors, states, options
    fm-parser/           # elementary streams, fragmentation
    fm-bsf/              # packet filtergraph
    fm-format/           # format SPI, mux/demux contracts
    fm-protocol/         # URI, capabilities, transport
    fm-device/           # input/output device SPI
    fm-hw-core/          # Device/Surface/Fence/caps
    fm-scale/ fm-color/ fm-resample/
    fm-filter/           # filter trait, caps, options, commands
    fm-registry/         # deterministic registry and build capabilities
    fm-plan/             # JobSpec → checked ResolvedPlan
    fm-runtime/          # scheduler, queue, sync, cancel, telemetry
    fm-probe/ fm-player/
    fm-sdk/ fm-abi/      # stable Rust and C APIs
    fm-cli/              # common parser/help + binaries
  providers/
    codecs/ formats/ protocols/ filters/ devices/
    hw/                 # Nvidia, Intel, Windows, Linux, Apple, Android
  bindings/
    c/ kotlin/ swift/
  tests/{unit,integration,conformance,differential,cli,hardware,fixtures}
  benches/ xtask/
  docs/{architecture,adr,contracts,release,reports}
  compat/{inventory.lock,capabilities.json,oracle.lock}
  dist/                 # generated packages, not source
```

Dependency direction: core/util → SPI and DSP → independent providers → registry → planner → runtime → consumer (SDK/CLI/player/probe/ABI). Here arrows mean build/use progression, not reverse crate dependency: consumer depends on upstream lower layers; core never depends on graph, devices or CLI. Registry collects feature-gated providers through explicit factories; no cycle between codec and formats. Hardware public types reside in platform-neutral core, concrete FFI in provider. No networking, threads, async runtime, file-system or GPU dependency imposed on basic core types. Demuxer and decoder use IO/caps, not each other's private APIs. Backend features have explicit Cargo gates; a release manifest lists actual feature set, versions, licenses and availability.

## 4. Core contracts (CORE-01..07)

### 4.1 Types and ownership

- StreamId/TrackId/NodeId/Epoch are distinct newtypes; IDs remain stable inside session until explicit replacement. StreamDesc records codec id/tag/parameters, extradata, timebase, disposition/language, type, metadata. Container model also includes chapters, programs, stream groups, attachments, timed data/timecode, cover art.
- Packet is compressed payload, stream ID, PTS, DTS, duration, key/corrupt/discard flags, position if known and typed side data. Unknown side data can be carried as opaque bytes tagged with origin; unsupported semantic conversion must report loss.
- Frame is typed decoded Video/Audio/SubtitleCue. Video records coded and visible geometry, planes/strides, chroma, alpha, color specification, interlace, sample aspect ratio and optional HDR. Audio records sample format, planar/interleaved, rate, count and ordered channel layout. No assumption one packet = one frame. Data/attachment track stays separate from decoded frame processing.
- Immutable shared payload with refcount; unique writer lease or explicit copy-on-write. Checked slices and offsets: validate negative stride, borders, chroma subsampling and dimensions before reading/writing; never expose uninitialised padding as image content. A buffer pool and quotas govern CPU, GPU and codec internal allocations. Constant-time clone is no guarantee of zero-copy after filtering. Memory domain is explicit; a hardware surface cannot be accessed as a CPU slice.
- HostFrame and HardwareFrame own their respective leases; GPU textures/surfaces remain live until last reference AND completion fence. Fanout clones handles, never deep-copies by default. Per-node telemetry exposes copies, allocations, pool pressure and transfers.
- FormatDesc, CodecParams and Options are typed values; no unstructured stringly-typed internal dictionaries except compatibility boundaries. Extensible metadata via namespaced/versioned fields.

### 4.2 Time, ordering and clocks

TimeBase is normalized positive rational; timestamp is Option<i64> with units attached, not a millisecond float. PTS/DTS/duration independently optional; zero is meaningful. Checked i128 rescale, explicit rounding; overflow returns error, no wrap. Permit negative starts, reordered B-frames and variable FPS. DTS orders decoding within the applicable track/muxer rules, PTS orders presentation. Timeline operations preserve media time separately from wall/NTP time and monotonic deadline clock. Explicit policies for timestamp synthesis, rescaling, edit lists, cut offsets, PTS wrap, discontinuity, gaps, audio priming and padding.

Golden timing case: 30,000 frames at 30000/1001 fps = 1001 seconds. Expected after documented delay compensation: 44,144,100 samples at 44.1 kHz or 48,048,000 at 48 kHz. Accumulating 33 ms per frame would lose 11 seconds. Carry rational/sample fractional remainder, never round at every intermediate conversion.

### 4.3 State machine and errors

A single owner for mutable codec/filter/muxer state, no uncontrolled shared mutable pointers. Codec/session contract: configure → ready → process → drain → EOF; cancel/reset/failure are separate states. Codec may produce 0..N items; input is consumed only if Accepted. NeedOutput returns the unconsumed input; an error also returns original ownership through PushError<T>. Pull returns Item, NeedInput or EOF. No simultaneous contradictory NeedInput/NeedOutput without progress. EOF is explicit, never substitute empty input/packet. finish/end_input once; drain all delayed decoder frames, graph/resampler tail, encoder and packet filter outputs, then trailer; reset(epoch) discards old state, unlike drain.

Illustrative API (design sketch, not production code):
```rust
pub trait Decoder {
    fn push(&mut self, packet: Packet)
        -> std::result::Result<PushOutcome<Packet>, PushError<Packet>>;
    fn pull(&mut self) -> Result<PullOutcome<Frame>, MediaError>;
    fn finish(&mut self) -> Result<(), MediaError>;
    fn reset(&mut self, epoch: Epoch) -> Result<(), MediaError>;
}
pub trait Encoder {
    fn push(&mut self, frame: Frame)
        -> std::result::Result<PushOutcome<Frame>, PushError<Frame>>;
    fn pull(&mut self) -> Result<PullOutcome<Packet>, MediaError>;
    fn finish(&mut self) -> Result<(), MediaError>;
    fn reset(&mut self, epoch: Epoch) -> Result<(), MediaError>;
}
```

Error classes: Unsupported (declared feature absent), InvalidData, ResourceLimit, Io/Timeout, HardwareLost, Cancelled, Internal; contextual chain stage/stream/node/input position/epoch and recoverability. NeedInput/Pending/Eof are control flow, not faults. No panic on malformed media; real error not silently converted into EOF or success. Hardware failure resolution must preserve stream contract.

### 4.4 Registry

Registry immutable per job. Descriptor stable ID, aliases, priority with deterministic tie-breaker, capability profiles/pixel/sample layouts, IO/seek requirements, provider type (native Rust/system/external), compiled features, version, license, options and defaults. Runtime dynamic caps (GPU/OS) checked separately and listed separately. Query by capability, not just string name. Feature listing must agree with code/evidence; no unsupported option shown as implemented.

## 5. Processing engine (GRAPH-01..05, RT-01..05)

```text
CLI / SDK / JNI / C ABI
   ↓
JobSpec — probe / resolve stream selectors — ResolvedPlan
   ↓
Source → Demux → Packet Parser → Split
          ├── Packet BSF ───────────────────→ Mux → Sink  [stream copy]
          └── Decoder → Frame Filter Graph → Encoder → BSF → Mux → Sink
                        ├─ Preview / Audio output
                        └─ Analyzer / raw frames
   ↓
Events, logs, metrics, cancellation and output receipts
```

JobSpec immutable declarative intent: inputs (URI/options/allowlist), stream selection, filters/conversion, encoders, output policies, resource limits. Planner probes with budgets, validates mappings, output caps, option types and licenses before opening destructive output. Resolve execution plan as separate graph from filtergraph AST. Typed ports Packet, Video, Audio, Subtitle, Data; negotiate caps across all edges. Insert conversions only by documented policy; strict mode refuses implicit quality loss or hardware transfer. Explain plan including graph nodes, format and timebase decisions, expected conversion, device transfer and resource ceilings. Support simple and complex graphs, multiple inputs/outputs, split/merge, sources/sinks, optional mapping, loopback decoders and supported cyclic filter configurations. Do not force all graphs into DAG; analyze strongly-connected components, allow feedback with explicit initial state/progress semantics, otherwise reject UnschedulableCycle. Unresolvable caps produce actionable node/pad diagnostic.

Execution uses bounded per-edge queues in elements AND bytes, backpressure credits, bounded CPU worker pools and I/O tasks, shared scheduler budgets; do not hold worker/locks waiting on a blocked sink. Source, decode, filter, encode and mux can progress concurrently. No unbounded tokio tasks, no nested codec thread explosion. Live source has explicit latency/drop policy aware of decode dependencies; offline never drops to catch up. Finite mux interleave buffer with documented sparse-track policy. Emit structured status, counters, PTS progress, memory/queue high-water, copies, drops, stalls. Cancel and format-change signals are not blocked by saturated data queue. Store job profile and counters in machine output.

Framesync on common rational time, not frame number: shortest/longest/repeat-last/passthrough configured per filter. Do not let absent subtitle packets block video indefinitely. Mid-stream format changes use descriptor/epoch barrier and re-negotiate; incompatible sink refuses or outputs new segment only by predeclared policy. Seek uses preceding access point, invalidate pre-seek queued work via incremented epoch, reset, preroll and discard until presentation target; pipe/live without DVR has explicit NotSeekable. Device loss may retry from reproducible checkpoint for file processing; live without replay point reports failure/discontinuity, not silent duplicates. Normal EOF, cancellation, error and partially written external output distinguishable.

## 6. Codec, bitstream and DSP architecture (CODEC-01..08, DSP-01..05)

### 6.1 Native codecs

Create a registry-driven codec SPI and independent provider modules; implement by specification and licensed test vectors rather than line-by-line translation. Decoder parsing/validation, entropy decoding, prediction/reconstruction, deblocking, picture buffers, output ordering; encoder rate control, presets, GOP/scene change, prediction/search, transforms, entropy coding, buffering and profile/level constraints. Dedicated parser handles partial access units, extradata and sample framing; BSF changes packet syntax without decoded Frame. Separate encode and decode direction, codec ID vs specific implementation, parser/BSF, profiles, pixel format, bit depth, channel layout, target/provider/options. Example: H.264 MP4→Annex B or AAC ADTS→ASC does not imply codec D/E support.

Mandatory implementation families (examples and waves; R00 must enumerate **every actual upstream registration**, not treat this list as exhaustive):
- Video: rawvideo, lossless FFV1, HuffYUV; JPEG/MJPEG, PNG/APNG, WebP, GIF, BMP, TIFF, JPEG2000; MPEG-1/2/4, H.263, H.264/AVC, H.265/HEVC, H.266/VVC, VP8/VP9, AV1, Theora, DV, ProRes, DNxHD/HR, CineForm/UtVideo and all other reference legacy/specialized codec entries. Decode/encode only if that operation exists in reference; unsupported profile must fail precisely.
- Audio: PCM all applicable packing/width/endian, FLAC, ALAC, WavPack, AAC including reference variants, Opus, Vorbis, MP1/2/3, AC3/EAC3, DTS, TrueHD/MLP, ADPCM, AMR, speech and legacy audio. Preserve gapless trim delay/channel map.
- Subtitles: SRT/SubRip, ASS/SSA, WebVTT, MOV_TEXT, TTML, DVB/DVD/PGS and teletext variants as present; text encoding, timed regions/styles, bitmap composition, fonts and attachments. Separate packet copy, decode to cues, encode, render.
- Raw, data, attached images and timed side streams: explicit treatment, not assumed unsupported.

Candidate reuse after pinned SHA, feature/license/quality audits: [Symphonia](https://github.com/pdeljanov/Symphonia) for audio decoding (not a general encoder); [rav1e](https://github.com/xiph/rav1e) AV1 encoding and [rav1d](https://github.com/memorysafety/rav1d) AV1 decoding. Do not infer native parity from crate name; audit native assembly/FFI separately. Implement remaining mandatory profile-specific paths in-house. No mandatory external FFmpeg.

### 6.2 DSP and media transforms

- fm-dsp contains scalar reference kernels, fixed/float contracts, integer overflow/saturation, deterministic rounding, dither policy; runtime ISA dispatcher for AVX2/SSE, NEON, additional architectures after independent evidence. Narrow, audited unsafe for platform integration or intrinsics, safe wrapper and checked bounds. Scalar remains reference fallback, not disabled after SIMD work.
- fm-scale/fm-color: nearest, linear, bicubic, Lanczos and remaining upstream algorithms; crop/resize, sample aspect and pixel formats, packed/planar/semi-planar, depth/endian, chroma location, odd dimensions and stride. Color matrix, range, color primaries, transfer, alpha, linearized transforms, HDR10 metadata/dynamic metadata correctness and explicit tone mapping. Renaming a color tag is not conversion. Side data after transform is kept only when still semantically valid, updated or loss reported.
- fm-resample: rational sample phases and state across chunks, delay/tail, channel identity, rate, remix, sample format planar/packed, dither/noise shaping, clipping, drift compensation, gapless. Impulse response, frequency response, split≈whole per numeric contract, long-run rate, layout impulse tests. Compare before accepting SIMD/hardware behavior.

Official refs: [codec API](https://ffmpeg.org/doxygen/trunk/group__lavc__encdec.html), [bitstream filters](https://ffmpeg.org/ffmpeg-bitstream-filters.html), [scaler](https://ffmpeg.org/ffmpeg-scaler.html), [resampler](https://ffmpeg.org/ffmpeg-resampler.html). Nightly docs are behavioral guides; freeze R00 reference to source release.

## 7. I/O, containers, protocols, devices (IO-01..03, FMT-01..06, NET-01..05, DEV-01..03)

### 7.1 I/O layer and demux/mux

Source/Sink separated. Explicit sequential reading/writing, optional seek/read_at/length/truncate capabilities, cancellation and deadline, ownership of descriptors. Files and pipes, memory, seekable custom sources and nonseekable streams share an IO interface; adapters for HTTP ranges and platform content descriptors. Probe is bounded by bytes/time/packets; preserve prefix on pipe; no unlimited lookahead or temp file emulation. EOF not temporary no data.
- demux: probe/open → header/stream info → packets + stream events → EOF; seek using index/keyframes; capped indexing; support malformed/truncated input with bounded diagnostics and documented recovery.
- mux: configure tracks and extradata → write_header → submit/interleave → drain → trailer → sink.finish. Local output uses staging/atomic replacement where possible; preserve original on failed verification. Stream output cannot unwrite already delivered bytes; report partial and do not claim success. Verify complete trailer/finalize. MP4 on pipe must use compatible fragmented mode or reject RequiresSeek before writing; no giant implicit buffer.
- Metadata: type/container/stream/group/program/chapter/attachment, language, ids, dispositions, cover art, metadata raw and interpreted, color/HDR/rotation/side data, chapters, edit lists, codec delay. Keep raw unknown only when supported; strict loss rejection before output, best-effort requires structured loss report. Stream copy preserves payload except explicit framing/BSF, with packet timestamps and metadata transformed as requested. Keyframe-constrained remux trim is not promised frame-exact unless proven.

Container families: MP4/MOV/ISOBMFF (fMP4, edits, metadata), Matroska/WebM, AVI, MPEG-TS/PS (wrap/discontinuity and PMT/PAT), ASF, FLV, MXF, WAV/RF64, Ogg (chaining), FLAC, AIFF, CAF, raw video/audio/elementary streams, image2/sequence, subtitle files, archives/specialized/old containers in reference. Separate mux/demux/probe/seek/metadata/pipe operations; no single checkbox for "MP4".

### 7.2 Protocol and adaptive stream layer

Separate low-level byte transport from container and playlist logic. Explicit URL policy and timeouts. Core file, pipe, memory, HTTP(S)/range support; TCP, UDP, TLS; RTP/RTCP transport with jitter/reorder/loss and source clock, SDP description, RTSP control; RTMP/RTMPS and other real-time protocols; HLS/DASH manifests, segment retrieval, discontinuity, VOD/live, rendition selection, timestamp continuity, bounded cache/queue/concurrency. SRT/RIST/other externally provided protocol adapters only in explicit profile unless native implementation covers reference. Full R00 inventory includes actual supported schemes/options, not just common ones. Encryption/DRM only reference-supported, documented and legally permitted functionality; no protected-media access bypass or unauthorized access. Credential redaction, TLS verification, explicit permission constraints, safe path and network policy propagated to nested manifest resources. No transparent silent retries producing duplicate frames/segments. Protocol choice and retries observable.

### 7.3 Devices and player sinks

Platform providers expose actual formats/caps and clock, capture buffers, latency, timestamps, hotplug/disconnect, cancellation, permission and lifecycle. Input/out device separate. Windows DirectShow/WASAPI and desktop/display capture as available; Linux V4L2, ALSA/PulseAudio/PipeWire/desktop portals as supported; macOS AVFoundation/CoreAudio; Android Camera/MediaCodec/audio/Surface, iOS AVFoundation/AVAudioSession. Other reference device families independently scoped. Test on real/authorized devices, synthetic-only verifies runtime semantics, never device parity. Keep display/audio abstractions out of headless binary.

Refs: [formats](https://ffmpeg.org/ffmpeg-formats.html), [protocols](https://ffmpeg.org/ffmpeg-protocols.html), [devices](https://ffmpeg.org/ffmpeg-devices.html), [HLS RFC](https://www.rfc-editor.org/rfc/rfc8216), [RTP RFC](https://www.rfc-editor.org/rfc/rfc3550), [Matroska RFC](https://www.rfc-editor.org/rfc/rfc9559).

## 8. Filters and GPU (FILTER-01..05, HW-01..05)

### 8.1 Filtergraph and coverage

Syntax parser handles labels, typed arguments, escaping, scoped expression evaluation, timeline expressions/commands, named pads, runtime changes. Compile text → AST → typed filtergraph → execution plan. Never evaluate external shell expressions. Every filter reports pad count/types, supported caps, latency, temporal state, flush semantics, metadata policy, thread safety. Negotiation selects converters/resamplers/uploads/downloads with reasons. FFmpeg-compat mode reproduces established policy; strict mode rejects implicit expensive or lossy transitions. Time-based overlay framesync and EOF semantics universal across multi-input filters where applicable.

Families: video crop/pad/scale/format/rotate/transpose/fps/setpts/trim/concat, overlay/alpha/blend/stack, deinterlace/denoise/sharpen, colorspace/tone-map/LUT, subtitles/text/timecode, detection and analysis, test patterns, frame id/timing, thumbnail/tile, quality metrics (PSNR/SSIM etc.); audio resample/aformat/atrim/asetpts/volume/pan/amix/amerge, loudness, compressor/gate/equalization/tempo/delay/fade, FFT-based transforms, generators and analysis; audio↔video visualization, sources/sinks, complex graph and loopback. Inventory reference filter names, aliases, options, accepted caps/backends and timeline modes. Do not replace graph by a set of fixed transformations; behavioral differences must be declared.

### 8.2 Hardware backend

fm-hw-core Device/FramesPool/Surface/Fence/capabilities with sealed provider extensions; explicit ownership, handle lifetime, device ID, formats/planes, tiling/usage, synchronization. System APIs need FFI; unsafe cannot leak into consumers. Backends:
- NVIDIA: NVDEC/NVENC/CUDA filters; separate codec vs compute support.
- Intel: oneVPL, QSV; Linux VA-API and possible GPU interop.
- AMD: AMF and compatible OS drivers, not presumed available.
- Windows D3D11/D3D12/Media Foundation as applicable; Linux Vulkan/VA-API, Apple VideoToolbox/Metal, Android MediaCodec/Surface. wgpu for generic GPU compute, not a video encoder itself.
- Reference auxiliary API providers (OpenCL, Vulkan, additional hardware paths) audited per exact capabilities; CPU path remains valid.

Caps include operation, codec, profile, resolution, bit depth, chroma, memory domain, device, direction, required sync; compile features not equal device support. Interop only when format/layout/usage/device and sync explicitly compatible. Transfer/copy recorded. Zero-host-copy means pixel planes do not travel over host RAM; not “no GPU writes”. Explicit require-hw and require-zero-host-copy policies fail if impossible; prefer-hw permits announced fallback without silent quality/profile/HDR changes. No device lost replay beyond safe semantic boundary.

Acceptance example: reference-profile 1080p H.264 VFR → NVDEC NV12 → same-GPU scale 720p → NVENC H.264. Compare independent decoding, geometry, time, color and exact transfer counters; host pixel-plane transfer bytes = 0 for zero-host-copy claim. Readout of compressed bitstream is separate. Real NVIDIA device/driver required; software emulation or missing driver = NOT_RUN, not PASS. Repeat for declared APIs and combinations. Compare HW encoders on quality/latency/bitrate rather than byte equality. Measure fps, realtime ratio, p95 first-frame and frame-time, peak RSS/VRAM, transfers.

Refs: [filtergraph and framesync](https://ffmpeg.org/ffmpeg-filters.html), [hardware context](https://ffmpeg.org/doxygen/trunk/hwcontext_8h.html), [NVIDIA SDK](https://developer.nvidia.com/video-codec-sdk), [oneVPL](https://github.com/intel/libvpl), [VideoToolbox](https://developer.apple.com/documentation/videotoolbox), [Android MediaCodec](https://developer.android.com/reference/android/media/MediaCodec).

## 9. External user interfaces (CLI-01..06, SDK-01..05, ABI-01..03, PLAY-01..04)

### 9.1 CLI: three tools

Independent names rffmpeg, rffprobe, rffplay (working names). Optional alternative aliases/wrappers only by explicit installation selection; do not overwrite existing ff* tools. User-facing help and error patterns stable. Behavior rather than exact branding matters. Compatible arguments in existing scripts must be verified, not accepted and ignored.

rffmpeg input:
- tokenizer preserving OS strings (Unicode path on Windows, non-UTF8 on Unix), quoting already handled by shell according to OS;
- ordered argument groups: global, per input, per output, stream selectors, repeated operators. `-ss` before vs after `-i` differs; options reset per file group. `-map`, optional and negative selectors, stream groups, default streams, mapping labeled and unnamed complex graph outputs, codec selection independent of stream selection;
- unresolved Plan → probe → ResolvedPlan (same model as SDK) → run. Preserve explicit `-c copy` with packet route; do not decode/encode unnecessarily;
- support common and advanced options in reference inventory: `-i`, `-f`, `-ss`, `-t`, `-to`, `-map`, `-c`, quality/bitrate/preset and rate control, `-vf/-af/-filter_complex`, streams, timing/mapping, hw flags, threads, metadata/disposition/chapter, progress/loglevel, overwrite controls and presets. Names/options/defaults from pinned baseline, not this illustrative list.
- stdout binary payload / structured output only; stderr diagnostics; `-progress`, `-nostdin`, `-y/-n`, broken pipe, Ctrl-C and exit statuses explicitly handled. Local overwrite authorized user option only. Compatibility error messages compare machine category/exit and selected texts where scripts rely on them.
- discover features with -version/-buildconf/-formats/-codecs/-encoders/-decoders/-filters/-protocols/-devices/-bsfs/-hwaccels and help from actual available registry. Add `--explain-plan` and JSON capability listing without confusing compatibility parser.

rffprobe: share Probe model and IO. Sections FORMAT, STREAM, PACKET, FRAME, CHAPTER, PROGRAM, STREAM_GROUP, TAGS, side data as defined in reference. Select streams, entries, intervals, counts, show error, JSON/XML/CSV/flat/INI/default writers where applicable. Preserve output field types, missing vs N/A, rational strings and array order; JSON structural equality and defined volatile-field exceptions; golden text formatting. No blind decode when packet-level probe requested. Probe on partial input and error exit defined.

rffplay: decode and playback using shared engine, bounded audio/video queues and master-clock policy (audio/video/external). Present/drop late frames per configured synchronization, volume, pause, step, seek, track and subtitle switching, EOF/loop, resize/close. Synthetic monotonic fake clock for deterministic tests; real display and audio and native device acceptance separate. Mobile exposes Player and Surface through SDK; no external ffplay process.

Compatibility scenarios (expected; not executed):
```bash
rffprobe -v error -show_entries stream=index,codec_name,time_base:format=duration -of json input.mp4
rffmpeg -nostdin -i multi.mkv -map 0:v:0 -map 0:a:1? -c copy out.mkv
rffmpeg -i input.mp4 -vf scale=384:768 -c:v h264 -c:a aac output.mp4
rffmpeg -ss 00:01:00 -i input.mp4 -t 20 -c copy clipped.mkv
rffmpeg -i input.mp4 -ss 00:01:00 -t 20 -c:v h264 -c:a aac clipped-exact.mp4
rffmpeg -i input.mp4 -vf fps=1 frames/%06d.png
```
For the last two trim routes, test seek semantics separately. Exact cuts through inter-frame encoded content typically require decoding/re-encoding; streamcopy only access-point-constrained unless proven. Encoder alias `h264` illustrative until R00 maps exact provider names/options; no CLI examples claimed executable today.

### 9.2 Rust SDK and C ABI

Public façade RegistryBuilder, Input, Output, Probe, PipelineBuilder, Session, Event/Progress, CapabilityQuery, Player; owned/borrowed packet/frame API, custom IO, host and device handles, typed options. No Tokio requirement in base SDK; optional async adapter. APIs accept explicit limits, cancellation tokens, error provenance. Immutable published descriptions and scoped event streams. Rust public stable API SemVer; MSRV policy pinned in R00; avoid committing internal implementation as ABI. API documentation with compiled examples and migration guides.

C ABI: stable opaque handles, fixed-width tags, size/length pairs, caller/owner release APIs, no cross-library allocator confusion. Version query and vtable structure size negotiation; append only compatible optional fields, major mismatch fail before init. Panic cannot unwind across FFI; define abort or safe error behavior. Callback thread affinity, buffer borrow lifetime, cancellation/re-entrancy, close waits for outstanding calls; no UAF or load/unload during active callbacks. No Rust dylib ABI promise.
- Native plugin model (optional trusted plugins): explicit registration, allowlisted preloaded/static mobile plugins, signed manifest/hash optional policy, separate process worker for untrusted plugins if needed. Same-process plugin is not containment. Do not autoload untrusted binaries from current working directory. Compatibility matrix for ABI major/minor, independently compiled C client N−1 against N, allocator/double-close policy, reject wrong major, platform architecture.
- LIBAV-ABI profile additionally requires verified public header layouts/offsets, ABI enum semantics, macros, dynamic symbols, ABI versions/SONAME, behavior of functions and real unmodified clients; not the same as custom ABI and not a requirement for using the Rust SDK. Do not republish libav* files under confusing names.

Refs: [ffmpeg](https://ffmpeg.org/ffmpeg.html), [ffprobe](https://ffmpeg.org/ffprobe.html), [ffplay](https://ffmpeg.org/ffplay.html), [Rust external ABI](https://doc.rust-lang.org/reference/items/external-blocks.html).

## 10. Platforms, builds and integration (PLAT-01..06)

| Target | Distribution and mandatory validation |
| --- | --- |
| Windows x64 MSVC; arm64 as declared | CLI .exe, DLL/Lib/header, signed installer or portable package with checksums, Unicode/long paths, pipes, CPU + real GPU profile |
| Linux x86_64 / arm64 | CLI, .so and SONAME, headers, documented libc baseline; CPU profile and actual capture/GPU tests; musl separately |
| macOS arm64 / x86_64 | native binaries/framework or dylib, OS baseline, signature/notarization requirements, VideoToolbox/Metal tests |
| Android arm64 | AAR containing JNI/.so, Kotlin wrapper, actual API/minSdk and NDK alignment policy, content URI through FD/stream, Surface, lifecycle, permission/cancel, real phone plus emulator |
| iOS arm64 | XCFramework device and simulator slices (device arm64 and simulator arm64 not interchangeable), Swift wrapper, audio interruptions, real-device tests; Xcode build |
| Headless server | no GUI/audio display requirement, minimal native build, no GPU requirement by default; optional authorized HW provider |

Common packaging: locked dependencies, reproducible toolchain, clean checkout source build, feature-specific binaries, licenses/third-party notices/SBOM, machine-readable capabilities, checksums and signing policy. Tested installed packages on clean hosts distinct from build success; handle missing driver, use CPU-only mode and diagnostic. Record macOS/iOS toolchain constraints. Cross-compile is not hardware verification. Android/iOS API adapters provide in-process shared libraries. A mobile build is not successful until a real app loads SDK and opens/decode/seek/export works from OS-approved file access. Store app permissions minimal. [Android NDK middleware](https://developer.android.com/ndk/guides/middleware-vendors), [Apple XCFramework](https://developer.apple.com/documentation/xcode/creating-a-multiplatform-binary-framework-bundle).

Integration examples:
- NCT_MOST: inspect inputs and deliver device-specific 384×768 H.264 video, no external process required for native SDK.
- Ad-integration-cutter: exact indexing, 1 s preview sampling, 20 s accurate clips, tolerant seek and verify duration/frames.
- Helix Engine: optional video/audio texture or cutscene SDK, GPU surface sharing only when actual interop verified, headless feature excludes playback UI.

These are product acceptance scenarios, not authorization to modify existing projects.

## 11. Security and distribution policy (SAFE-01..05, LEGAL-01..03)

Design media input as untrusted. Rust memory safety helps but does not prevent logical resource exhaustion. Validate input sizes, offsets, recursion, streams/attachments, dimensions and plane sizes, packet payload, channel/sample counts, graph queue/event depth, work quota before allocation. Limits configurable, documented, deterministic errors. Isolate unsafe to FFI/optimized kernels with documented invariants and focused review. No external process, local file, plugin or network access merely because a media file references it. Network protocol allowlist and path restrictions inherited by nested sources, redirects and manifests; use standard TLS, credentials redacted and absent from media logs. File-only profile does not fetch network by default. Hosted transcode mode worker separate from control process, bounded resources/RSS/time and no uncontrolled writes or callbacks. No automatic external access in tests. Use only owned/licensed benign media and local synthetic edge cases for conformance.

Supply chain: lockfile and dependency/license review, pinned toolchains and release provenance, SBOM, reproducible candidate package, vulnerability response and signed release policy. Keep every origin (original independently authored Rust, reused Rust crate, generated tables, spec-derived constants, platform SDK, test corpus) recorded. Direct translation of upstream C code is not independent authoring and doesn't remove license obligations. FFmpeg licensing depends on enabled components ([official licensing](https://ffmpeg.org/legal.html)); GPL and nonfree configurations cannot be assumed distributable as permissive software. Patent/trademark concerns distinct from copyright; review codec/profile/operation/country/distribution and SDK agreements before enabling public support. Record blockers without redefining release denominator. Proposed default MIT/Apache-2.0 dual license only for independently authored permissible core after owner and specialist validation; external dependencies may require distinct profiles. Test assets require separate provenance/redistribution checks. This is engineering gating, not a legal determination.

## 12. Full capability inventory and evidence (COMPAT-01..04)

R00 MUST generate and lock a complete inventory from FFmpeg 9.1 source release:
- record exact validated source archive hash, git revision/tag if available, toolchain, build flags/patches, test corpus revision, OS/arch, external dependency versions and device/driver profiles. Pin source release docs; nightly docs only explanatory.
- For each baseline build, capture ffmpeg `-buildconf -version` and independent queries `-formats`, `-muxers`, `-demuxers`, `-codecs`, `-encoders`, `-decoders`, `-filters`, `-bsfs`, `-protocols`, `-devices`, `-hwaccels`. Collect `-h` by component, exact alias and private/public option defaults/ranges. Use upstream registration/source and documented iteration APIs (av_codec_iterate, av_parser_iterate, av_bsf_iterate etc.) to include parsers and disabled registrations. A restricted single build does not define entire denominator. Distinguish built-in and external build/config-dependent features. Reference is for qualification only.
- Create normalized rows by official registration, operation, variant/profile/level/bit-depth/pixfmt-or-samplefmt, provider, target, required profile, comparator and tests. Include explicit shared APIs, CLI-specific features and platform operations. For huge format-capability combinations, partition equivalence classes with documented justification, boundary samples and a complete mapping to classes. Do not invent a numeric claim of 100% before extracting counts.
- Track all reference entries including uncommon ones; classify physically unavailable or legally restricted target as explicit N/A (with evidence) or BLOCKED. CPU feature may require native Rust path even if platform adapter exists. A feature outside lawful public profile cannot be silently removed from FULL.
- Every registry item and help entry maps to inventory row(s). Static descriptors and runtime capability probe reconcile; required rows without tests/evidence block 1.0; unknown options fail.
- Compatibility statuses per row: OPEN (not started), IN_PROGRESS, PARTIAL (missing mandatory behavior), BLOCKED (documented obstacle), DONE (all scoped mandatory behavior implemented, qualification incomplete), VERIFIED (evidence exact candidate SHA/platform/backend/profile), justified N/A. Check outcomes separate: PASS, FAIL, NOT_RUN, UNKNOWN, N/A. DONE is not PASS. Coverage numerator only VERIFIED applicable mandatory rows; report uncleared BLOCKED count and counts by class/platform. No averaging across profiles to hide missing coverage.

Sample row schema (examples only, not exhaustive inventory):
```json
{
  "id":"C-FLAC-D-24STEREO-LINUX",
  "reference":"FFmpeg-9.1",
  "reference_revision":null,
  "reference_build_profile":"linux-native",
  "family":"codec",
  "name":"flac",
  "operation":"decode",
  "variant":"24-bit stereo",
  "target":"x86_64-unknown-linux-gnu",
  "provider":"native-rust",
  "required":true,
  "comparator":"sample-exact; timestamp; channel layout; seek and drain",
  "case_ids":["T-FLAC-POS-001","T-FLAC-NEG-001"],
  "gate":"R03",
  "status":"OPEN",
  "evidence":null
}
```
The sample is a design input, not a discovered upstream registration count. R00 output must contain actual pinned metadata and exhaustive normalized operation inventory, schema-validated and version-controlled.

## 13. Development and release pipeline (R00–R12)

Serial prerequisites enforce architectural correctness. Where independent subsystem work can be done in parallel, agree on stable SPI and use separate branches. Deliver vertical slices through CLI + SDK + receiving module, not isolated dummy structures. No unapproved scope expansion, regenerated tests to match errors, weakening gates, silent dependency substitution or automatic merge/release.

| Gate | Scope (mandatory) | Dependencies | Exit evidence |
| --- | --- | --- | --- |
| R00 | Baseline, inventory.lock, architecture/ADR, licensing, toolchain, perf protocol | — | Verified reference digest; complete capability denominator; versioned manifests; CI/evidence format |
| R01 | Core types, metadata/time, pool/error, registry and common SPI | R00 | ownership, rational, overflow, quotas, state contracts, compile examples |
| R02 | First vertical slice, IO and WAV PCM, scalar DSP, planner/runtime CLI/probe SDK | R01 | WAV→resample→WAV, file + pipe + cancel, deterministic independent comparison |
| R03 | All codec/BSF/parser families in waves | R02 | D/E/P/BSF profiles and independent conformance, scalar + SIMD per reference |
| R04 | All container/metadata families | R02 | bidirectional interop, seek/fMP4/VFR, copy payload/side-data; mux/demux independent verification |
| R05 | Filtergraph and full filter/scaler/resampler semantics | R02 | caps negotiation, graph/framesync, runtime change, every reference filter row |
| R06 | Protocols, adaptive/live, file/pipe IO coverage | R02, R04 | local authorized fixtures, deadline/reconnect/latency/partial outputs, long stream consistency |
| R07 | Hardware backends and acceleration | R03, R05 | device matrices, CPU fallback, actual hardware and transfer measurement |
| R08 | Devices and player | R03, R04, R05 | physical devices/platform playback, fake clock A/V tests, permissions, seek, subtitles |
| R09 | CLI parity, probe writers, SDK, custom C ABI and bindings | R03, R04, R05, R06, R08 | script behavior, examples, N−1 ABI, native integration |
| R10 | All platform distributions and integration | R07, R09 | installation/run on clean desktop and device mobile targets, artifacts/checksums/SBOM |
| R11 | Full normative/differential/stress/performance/security and completeness audit | R00–R10 | independent review, reproducible reports exact RC SHA, no required gaps |
| R12 | 1.0 final release | R11 | frozen full profile manifest, all applicable mandatory rows VERIFIED, signed/reviewed packages and reports, owner approval |

R03/R04/R05 may be worked independently once R01/R02 SPI agreed; use coordinated tests for interdependent capabilities. Work within each:
- R03.1 PCM/rawvideo, lossless/audio/image codecs (FLAC, PNG, FFV1, etc.).
- R03.2 popular H.264/AAC/Opus/VP8/VP9/AV1 and parser/BSF paths.
- R03.3 HEVC/VVC/profiles, professional codecs, complex subtitles, HDR and all remainder inventory; verify each actual exposed direction.
- R04.1 MP4/MOV and Matroska/WebM; R04.2 MPEG TS, Ogg/WAV/FLAC/raw; R04.3 all remainder, metadata/negative interop.
- R05.1 single input filters and formats; R05.2 complex graphs, multiple streams, expressions, timeline and dynamic changes; R05.3 all remaining filters/backends/metrics.
- R06.1 files/pipe/http, range; R06.2 RTP/RTSP/RTMP and adaptive; R06.3 all remaining transports, local fixtures and platform profiles.
- R07.1 CPU dispatch and shared hw types; R07.2 NVIDIA end-to-end including user's RTX 3060 if real device available; R07.3 all other hardware paths, independent caps and interoperability. Actual Windows hardware acceptance needs real host.
- R08/R09 each target has own evidence, including debug/release installed artifact, multiple streams and unsupported operations. CLI and SDK continuous skeleton in R02, final parity only R09.
- R10/R11 do not excuse earlier missing functionality.

**Milestone profiles:** 0.1 foundation (R00–R02), 0.2 practical media core (common vertical cases of R03/R04), 0.3 processing/live (required portions of R05/R06), 0.4 HW/device/player (R07/R08), 0.5 platform SDK/CLI (R09/R10). These are proposed internal milestones; not a promise of feature completion or delivery date. After them close all remaining inventory, independent acceptance and a 1.0 RC. The FULL release cannot proceed with required implementation missing; if the owner chooses a narrower early release, give it explicitly different profile label and publish remaining denominator separately.

Development loop for each slice: read AGENTS and relevant contracts → compare exact current HEAD and previous evidence → create scope with requirement IDs and permitted paths → implement smallest complete feature → add positive/negative scenarios → run only authorized gates (obey user's test restrictions) → static diff/review → update matrix and report with SHA and explicit outstanding acceptance → next slice only if prerequisites complete and no blocking implementation defect. Keep one workspace and avoid over-writing unrelated local changes. No merge on failed checks; no automatic tag.

## 14. Test architecture and verification matrix (QA-01..08)

Use multiple independent evidence sources, not FFmpeg as sole truth. [FATE](https://ffmpeg.org/fate.html) upstream regression corpus and tests only where rights permit; run reference suite on reference binary and port equivalent Rust tests through adapter. [IETF FLAC corpus](https://github.com/ietf-wg-cellar/flac-test-files), [AOMedia AV1 decoder verification tool](https://aomedia.org/av1-video-decoder-verification-tool/) plus normative vectors and curated synthetic own examples. Every fixture record case ID, license/provenance, content hash, variant/provider/target, expected error or comparator and tolerance. No copyrighted sample distribution without permission. Separate developer runs from independent qualification on clean exact candidate and driver/OS.

| Group | Comparator and exit |
| --- | --- |
| T-CORE | Timebase, i128 boundaries, timestamp missing≠0, checked frame layout, memory ownership, pool/fence, seek-epoch stale output |
| T-DECODE | Lossless integer canonical sample/planes exact; lossy decoder normative compliance/allowed numeric tolerances; correct timeline, stream/side data; no padding comparisons |
| T-ENCODE | Independent decoder and valid bitstream, profile/level/rate/format constraints, expected quality at bitrate/preset, timestamps and drain; lossy byte equality not required |
| T-REMUX | Both reference→Rust and Rust→reference; packets payload exact when no framing change, otherwise compare normalized elementary streams and decoding; PTS/DTS/duration, chapters, attachments/metadata/gapless |
| T-DSP | scalar vs SIMD checked precision, stride/odd sizes, range/matrix/HDR, alpha, layout impulses, resample phase/tail and long duration |
| T-GRAPH | split/merge/overlay on mixed rates, secondary EOF, captions sparse source, format change barrier, supported feedback, reject invalid caps/cycles, cancel at saturated queue |
| T-CLI/SDK | golden scenarios (scope/order, mapping, probe types/JSON writers, pipe/error/overwrite semantics), identical plan via SDK, stable independent C client |
| T-STREAM | authorized local stream fixtures: nonseekable fragmented input, delays, reconnect, segment discontinuity, VFR, B-frames, wrap, valid trailer, no duplicates |
| T-PLAY/HW | fake-clock unit and real hardware physical devices; device fallback policy, audio/video sync, latency, host transfer accounting, disconnect |
| T-INPUT | Defensive limits, cancellation and graceful structured errors on malformed/truncated or very large benign fixtures; no unexpected paths/network or writes |
| T-PERF | performance SLA and repeatable compare, no unrelated baseline change |
| T-INSTALL | clean system exact artifact and feature manifest, executable help, CPU-only, driver present/absent, mobile app loading library |

Important case details:
- PCM/FLAC compare full native requested sample width and channel; default reference framehash may convert audio to s16, so set explicit sample format or use independent canonical samples. Check audio ranges ignoring irrelevant packetization after explicit delay policy.
- 3-hour media timeline regression: document A/V drift budget and verify no accumulated rounding; deterministic sample count expectation independent of clock jitter. Video VFR/B-frames, negative timestamps, chapter markers, sparse subtitles and side stream.
- MP4 with fMP4 on stdout, WAV and raw file/pipe, demux seek, independent ffprobe on produced media, reference input read by Rust. Probe error distinguish short input/unsupported.
- Native hardware case NVDEC → scale → NVENC must prove actual transfers and decoded output; fake driver neither pass nor hardware evidence.
- CLI map with optional absent audio works; nonoptional absent does not. No ignored unsupported option. Cancel local output should leave previous data intact; output to network documented as partially sent when applicable.
- No published feature counts unless matched with exact reference inventory, automated test logs and reports. Test matrix MUST map every required row to cases; skipped/unavailable/unknown do not count as VERIFIED.

## 15. Performance engineering (PERF-01..05)

Avoid language benchmark myths. FFmpeg has highly optimized C/assembly and multi-decade accumulated algorithms; Rust alone cannot guarantee speed. Aim competitive throughput and memory, then prove per scenario.

Initial declared performance protocol:
- lock inputs, codecs/profile, bitdepth/colorspace, parameters, target bitrate/quality and preset, thread count, CPU ISA, compiler flags, OS, power/governor, disk/storage, device/driver versions; compare same settings, same quality/latency tradeoff, file I/O vs processing-only separate.
- Compare cold and warm runs, CPU and HW separately. At least 10 repetitions in controlled release benchmark per scenario; report median and p95 or dispersion; capture effective fps and real time factor, first-frame latency and frame-time, peak RSS/VRAM, CPU/GPU utilization, copies and transfer bytes. Do not assert comparative advantage without measurements.
- Proposed baseline workloads: raw/WAV PCM decode plus resample; 1080p H.264 software decode→scale→encode at matched quality; 4K HEVC/AV1 profile cases; 384×768 DOOH conversion; packet-copy multi-stream; clip extraction at 1 s and frame-exact; long-stream low-latency, hardware 720p route; Android arm64 preview battery/thermal behavior. Include tiny inputs to measure startup overhead.
- Proposed policy to review in R00: no reproducible throughput regression >5% or RSS regression >10% against previously accepted reference scenario without explicit review. These are suggested thresholds, not measurements. Define target SLA per media/profile/device and justify numeric quality budgets (normative bounds and objective metrics); do not conflate source parity and speed parity. Comparative speed vs FFmpeg reported separately, no blanket promise faster on every codec. Full release blocks if the agreed per-profile hard budgets fail.
- Bounded resource tests: repeated seek/start/stop, high fanout, live backpressure with slow sinks, long-running memory plateau, GPU surface lease recycling and thread count. Codec internal buffers counted in memory budget, not only visible queues.

Implementation performance priorities: zero-copy within domain, preallocated buffer pools and locality, typed codecs, checked scalar reference followed by dynamic SIMD, deterministic multi-thread scheduling, data-driven optimizations only after profiling, CPU↔GPU explicit transfers, avoid gratuitous decoding for demux/remux/probe. Public SDK exposes streaming rather than forcing entire file into RAM. No requests to tune security limits simply to improve benchmark.

## 16. Evidence and release gates

Maintain docs/reports/Rxx.md and capability records; include:
- Scope, prerequisite status and exact source SHA, reference digest/config, expected behavior, changed paths and dependency/compatibility decisions.
- Cases/fixture hash, platforms/hardware/toolchain, actual commands, results per check PASS/FAIL/NOT_RUN/UNKNOWN/N/A, artifacts and checksums, raw logs, performance stats, independent reviewer and date.
- Known implementation gaps, qualification debt, next action, rollback; source-only completed work may be DONE if all obligatory contracts exist, but not VERIFIED.
- Release RC provenance, native feature manifest compared with inventory, per-target coverage, missing or blocked rows, licensing approvals and compatibility differences. Zero unresolved required gaps, unresolved severity blockers, hidden fallback or skipped qualification cannot be declared 1.0 FULL. Status is mechanically checked against manifest; validate schema/hashes and independently review evidence substance.

R12 formally blocks if any required prerequisite not VERIFIED on release candidate, any applicable required capability not VERIFIED or with wrong SHA, failed required test, unreviewed exclusions, unapproved deliverability/legal state or artifacts built on inconsistent source. Review required; owner approval to publish; version tags only after acceptance. No bypass flag. Version number tracks product contract and does not imply implementation completion.

## 17. First implementation assignment (Astra 6.2 / Codex)

Do not start by implementing H.264 or porting thousands of FFmpeg source files. Start with R00 where actual project repo exists or is explicitly created:
1. Establish one Rust workspace, lock toolchain, document architecture and explicit no-FFmpeg-runtime invariant, features and target profiles.
2. Extract reference inventory from signed/pinned 9.1 archive and controlled reference builds. Generate normalized required matrix, exact counts, context and hashes. No placeholder declarations advertised as capabilities.
3. Establish CI schema validator, gate reader, check exact SHA reports. R00 baseline includes a minimal reference fixture and repeatable baseline metric method; scope and license decisions recorded as ADRs.
4. R01 implement safe core types/time/IDs/error, checked buffer ownership and codec SPI state machine; test rational and backpressure invariants with synthetic local inputs (if allowed).
5. R02 implement actual end-to-end WAV PCM conversion on a bounded graph including demux, DSP/resample, encode and mux, probe and SDK. Verify on local fixtures in both directions. No mock provider substituted as codec.
6. Only after R02 accepted, expand R03/R04/R05 in parallel by dependency graph. Each PR closes named mandatory rows with code and exact evidence. At gate status PARTIAL/BLOCKED fix the dependency, do not claim completion. Where user has forbidden local test/build, write tests and report NOT_RUN; do not trigger extra runs to bypass the instruction.

Proposed ADRs for R00:
- ADR-001: independent native Rust implementation, reference-only FFmpeg.
- ADR-002: seven-library role mapping and noncyclic crates.
- ADR-003: one ownership model and checked rational timestamps.
- ADR-004: synchronous SPI + scheduler with bounded backpressure, optional async consumers.
- ADR-005: explicit memory domains, no hidden copies and platform hardware boundary.
- ADR-006: native Rust, OS backend and external optional provider distinction.
- ADR-007: pinned parity denominator and separate CLI / Rust SDK / own C ABI / optional libav ABI.
- ADR-008: license and IP/provenance policy, corpus rights and public packaging gates.
- ADR-009: supported target profiles, MSRV, dependency review, feature manifest.
- ADR-010: deterministic test and performance comparison.

These decisions are proposed, not already implemented or approved in a repository. The archive is a design handoff and schema seed, not a codebase or built FFmpeg binary.

## 18. Primary technical sources and future evidence

- [FFmpeg 9.1 release archive and versions](https://ffmpeg.org/download.html), [project library architecture](https://ffmpeg.org/about.html), [FFmpeg documentation and component index](https://ffmpeg.org/documentation.html).
- [FFmpeg codec send/receive contract](https://ffmpeg.org/doxygen/8.0/group__lavc__encdec.html), [AVPacket](https://ffmpeg.org/doxygen/8.0/structAVPacket.html), [AVFrame](https://ffmpeg.org/doxygen/8.0/structAVFrame.html) — conceptual API; R00 must correlate with 9.1.
- [Demux API](https://ffmpeg.org/doxygen/trunk/group__lavf__decoding.html), [Mux API](https://ffmpeg.org/doxygen/trunk/group__lavf__encoding.html), [filters](https://ffmpeg.org/ffmpeg-filters.html), [FATE](https://ffmpeg.org/fate.html), [FFmpeg legal](https://ffmpeg.org/legal.html).
- Standards and providers linked in their corresponding sections. Official sources used for architectural contracts; estimates, budgets, crate structure, release profile and milestones are our engineering design, not upstream benchmark claims.
