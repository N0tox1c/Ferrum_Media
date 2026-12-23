# Ferrum Media — трассировка требований

Проектная матрица: реализация R00 начата, остальные строки OPEN. Это **не полный каталог регистраций FFmpeg**; R00 извлекает отдельный полный inventory, связанный с этими требованиями. Для каждой строки обязательны тесты и evidence, прежде чем ставить VERIFIED.

| ID | Gate | Требование | Статус |
| --- | --- | --- | --- |
| CORE-01 | R01 | Media IDs and descriptor model | OPEN |
| CORE-02 | R01 | Packet and frame type contracts | OPEN |
| CORE-03 | R01 | Checked buffer and memory ownership | OPEN |
| CORE-04 | R01 | Rational time, timestamp and duration | OPEN |
| CORE-05 | R01 | Codec state, drain/reset and errors | OPEN |
| CORE-06 | R01 | Deterministic capability registry | OPEN |
| CORE-07 | R01 | Typed metadata and side data | OPEN |
| IO-01 | R02 | Source/Sink interfaces, file/pipe | OPEN |
| IO-02 | R06 | Bounded probing and nonseekable replay | OPEN |
| IO-03 | R06 | Deadline, cancellation, safe local output | OPEN |
| GRAPH-01 | R02 | JobSpec and validated plans | OPEN |
| GRAPH-02 | R05 | Whole-graph capability negotiation | OPEN |
| GRAPH-03 | R05 | Branched multi-input/output and feedback | OPEN |
| GRAPH-04 | R05 | Framesync, format epochs | OPEN |
| GRAPH-05 | R05 | Graph diagnostics and explain plan | OPEN |
| RT-01 | R02 | Bounded scheduler vertical slice | OPEN |
| RT-02 | R06 | Credit/backpressure on every domain | OPEN |
| RT-03 | R06 | Offline/live drop policies and interleave | OPEN |
| RT-04 | R06 | Seek/reset/cancellation/EOF | OPEN |
| RT-05 | R06 | Telemetry, resource and device failure handling | OPEN |
| CODEC-01 | R03 | Decoder SPI and native implementations | OPEN |
| CODEC-02 | R03 | Encoder SPI and native implementations | OPEN |
| CODEC-03 | R03 | Elementary stream parsers | OPEN |
| CODEC-04 | R03 | Bitstream filter registry and execution | OPEN |
| CODEC-05 | R03 | Video profiles and subsystems | OPEN |
| CODEC-06 | R03 | Audio profiles and gapless processing | OPEN |
| CODEC-07 | R03 | Image/subtitle/data codec operations | OPEN |
| CODEC-08 | R03 | Legacy/specialized reference inventory completion | OPEN |
| DSP-01 | R02 | Scalar PCM transformation baseline | OPEN |
| DSP-02 | R05 | Scalar DSP wide precision | OPEN |
| DSP-03 | R05 | SIMD and dispatcher conformance | OPEN |
| DSP-04 | R05 | Pixel scaling and colorspace/HDR conversion | OPEN |
| DSP-05 | R05 | Resampler, remix/layout and drift control | OPEN |
| FMT-01 | R04 | Probe/demux and indexes | OPEN |
| FMT-02 | R04 | Mux/interleave/trailer | OPEN |
| FMT-03 | R04 | MP4/MOV and Matroska/WebM parity | OPEN |
| FMT-04 | R04 | Transport and remaining containers | OPEN |
| FMT-05 | R04 | Metadata/chapters/attachments | OPEN |
| FMT-06 | R04 | Nonseekable and bidirectional interoperability | OPEN |
| NET-01 | R06 | Transport interfaces and policy | OPEN |
| NET-02 | R06 | HTTP/TCP/UDP/TLS capabilities | OPEN |
| NET-03 | R06 | RTP/RTSP/RTMP and other realtime schemes | OPEN |
| NET-04 | R06 | HLS/DASH adaptive pipelines | OPEN |
| NET-05 | R06 | Full protocol inventory/recovery and deadlines | OPEN |
| DEV-01 | R08 | Input/capture device adapters | OPEN |
| DEV-02 | R08 | Output/presentation device adapters | OPEN |
| DEV-03 | R08 | Device permissions and hardware acceptance | OPEN |
| FILTER-01 | R05 | Typed parser and filter SPI | OPEN |
| FILTER-02 | R05 | Video filter inventory | OPEN |
| FILTER-03 | R05 | Audio filter inventory | OPEN |
| FILTER-04 | R05 | Cross-media/analysis/source/sink inventory | OPEN |
| FILTER-05 | R05 | Temporal commands, multigraph and dynamic effects | OPEN |
| HW-01 | R07 | Hardware caps and provider types | OPEN |
| HW-02 | R07 | NVIDIA path | OPEN |
| HW-03 | R07 | Intel/AMD/platform integrations | OPEN |
| HW-04 | R07 | GPU filters and interop/zero-host-copy | OPEN |
| HW-05 | R07 | Fallback/driver/device loss tests | OPEN |
| CLI-01 | R02 | Minimal CLI parsing and dispatch | OPEN |
| CLI-02 | R09 | Ordered option groups and mappings | OPEN |
| CLI-03 | R09 | Conversion and copy behavior inventory | OPEN |
| CLI-04 | R09 | Help/capability lists and diagnostics | OPEN |
| CLI-05 | R09 | Probe selectors/writers parity | OPEN |
| CLI-06 | R09 | Exit/progress/pipes/overwrite compatibility | OPEN |
| SDK-01 | R02 | Shared pipeline SDK vertical slice | OPEN |
| SDK-02 | R09 | Typed stable Rust façade | OPEN |
| SDK-03 | R09 | Custom IO, state and events | OPEN |
| SDK-04 | R09 | Headless/mobile and player APIs | OPEN |
| SDK-05 | R09 | Kotlin/Swift examples and release docs | OPEN |
| ABI-01 | R09 | Opaque C handle ABI and ownership | OPEN |
| ABI-02 | R09 | Version negotiation and plugin contracts | OPEN |
| ABI-03 | R09 | Independent client, callback and lifecycle verification | OPEN |
| PLAY-01 | R08 | A/V master clock and bounded queues | OPEN |
| PLAY-02 | R08 | Pause/step/seek and track switching | OPEN |
| PLAY-03 | R08 | Rendering/subtitles/loop/output | OPEN |
| PLAY-04 | R08 | Platform audio/video, device/hardware playback evidence | OPEN |
| PLAT-01 | R00 | Reference platform profile definition | OPEN |
| PLAT-02 | R10 | Windows and Linux installs | OPEN |
| PLAT-03 | R10 | macOS installs | OPEN |
| PLAT-04 | R10 | Android AAR/JNI integration | OPEN |
| PLAT-05 | R10 | iOS XCFramework integration | OPEN |
| PLAT-06 | R10 | Package reproducibility/capability manifest | OPEN |
| SAFE-01 | R11 | Checked input resource limits | OPEN |
| SAFE-02 | R11 | Explicit filesystem and network policies | OPEN |
| SAFE-03 | R11 | Unsafe and FFI boundary review | OPEN |
| SAFE-04 | R11 | Hosted execution limits and cancellation | OPEN |
| SAFE-05 | R11 | Dependency and release security controls | OPEN |
| LEGAL-01 | R00 | Source provenance, license scope and policy | OPEN |
| LEGAL-02 | R10 | Asset/dependency distribution and notices | OPEN |
| LEGAL-03 | R11 | Codec/region distribution and independent review | OPEN |
| COMPAT-01 | R00 | Frozen comprehensive reference denominator | PARTIAL |
| COMPAT-02 | R11 | Row schema and registry consistency | OPEN |
| COMPAT-03 | R11 | Exact-candidate capability evidence | OPEN |
| COMPAT-04 | R11 | No omitted mandatory capabilities at complete release | OPEN |
| QA-01 | R11 | Core/time and ownership unit tests | OPEN |
| QA-02 | R11 | Codec normative and independent decode | OPEN |
| QA-03 | R11 | Container remux and metadata two-way tests | OPEN |
| QA-04 | R11 | DSP and filter graph scenarios | OPEN |
| QA-05 | R11 | CLI/SDK/ABI comparison | OPEN |
| QA-06 | R11 | Streaming/device/hardware lifecycle tests | OPEN |
| QA-07 | R11 | Input limits and controlled stress verification | OPEN |
| QA-08 | R11 | Independent full release qualification | OPEN |
| PERF-01 | R07 | Benchmark methodology and hardware accounting | OPEN |
| PERF-02 | R11 | Normalized codec and graph throughput | OPEN |
| PERF-03 | R11 | Memory and latency budgets | OPEN |
| PERF-04 | R11 | Long-run stability and regression thresholds | OPEN |
| PERF-05 | R11 | Exact candidate measurement and review | OPEN |
