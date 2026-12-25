# Ferrum Media — R00 foundation

Самостоятельный аналог FFmpeg 9.1 на Rust. Это первый инженерный срез, а не работающий транскодер. Оригинальный FFmpeg — только независимый reference/oracle; в поставляемом runtime его не будет.

## Архитектура

- `docs/architecture/FERRUM_MEDIA_1.0_ARCHITECTURE.md` — спецификация 1.0.
- `docs/architecture/REQUIREMENTS.md` — 106 проектных требований.
- `compat/release-gates.json` — 13 шлюзов R00–R12, design seed.
- `compat/capability-example.json` — пример схемы, не каталог готовых возможностей.

## Первый цикл R00

Python 3 и GnuPG нужны только для инженерных reference/qualification инструментов, не для будущего runtime.

1. Подготовить офлайн оригинальные файлы `ffmpeg-9.1.tar.xz`, `ffmpeg-9.1.tar.xz.asc`, `ffmpeg-devel.asc` с официальной страницы `https://ffmpeg.org/download.html` и указанного там ключа. Не использовать непроверенный архив.
2. Проверить подпись, fingerprint и хеши, извлечь только подтверждённый архив в новый каталог:
   `python3 tools/reference_fetch.py --inputs /path/to/official-inputs --out /path/to/new-reference-dir`
3. Извлечь наблюдаемые регистрации из проверенного архива:
   `python3 tools/source_inventory.py --source /path/to/ffmpeg-9.1.tar.xz --expect-version 9.1 --expected-sha256 <verified-digest> > static-observations.json`
4. Снять независимые фактические runtime-списки сборок эталона и объединить наблюдения с исходными регистрациями, опциями, профилями, системными и правовыми ограничениями. Полный каталог замораживается только после сверки, не автоматически по одному списку.
5. Проверить текущий проектный статус: `python3 tools/check_release.py --mode inspect`. Код завершения inspect означает валидность структуры отчёта, а не готовность. Полный режим (`--mode full`) должен блокировать выпуск, пока нет всех обязательных доказательств.

## Проверки

`bash ci/check-foundation.sh` — тесты собственных инженерных инструментов и Rust crates, если доступен закреплённый toolchain. Отсутствие компилятора выводится как NOT_RUN и не превращается в успех. Не запускать эталонный код на недоверенном медиа и не считать системный FFmpeg 7.x эталоном 9.1. Смотрите фактические отчёты в `docs/reports/`.

R01 (ядро времени, памяти, packet/frame и SPI) начинается после закрытия R00 согласно AGENTS.md. Сборка, наличие инструментов или тестов не доказывают совместимость FFmpeg.

### Каталог установленной сборки эталона

```bash
python3 tools/reference_snapshot.py --binary /abs/to/ffmpeg --output snapshot-dir --profile linux-reference --expected-binary-sha256 "$APPROVED_BINARY_SHA256" --all-help
```

Код 3 означает неполное наблюдение либо несоответствие версии; 0 означает только полноту запрошенных CLI-списков, а не полный паритет. См. R00_SNAPSHOT.md и R00_GATES.md для форматов отчётов. 

## R00 continuation: offline collection, evidence and reference baseline

Фактические входы: три официальных файла эталона и независимо одобренный SHA **локального** исполняемого FFmpeg 9.1 (другая сущность, чем SHA исходного архива). Работать только с выбранными пользователем, стабильными локальными путями. Автоматический сбор не закрывает gate.

```bash
python3 tools/r00_collect.py --inputs /path/to/official-inputs \
  --binary /abs/to/ffmpeg --binary-sha256 "$APPROVED_BINARY_SHA256" \
  --profile linux-reference --output /path/to/new-collection
```

Сначала проверяет подпись; без неё эталонный executable не запускается. Затем static observations, CLI snapshot и диагностическая сверка, content-addressed staging. `collection.json` всегда PARTIAL (код 3 при STAGED, 2 при BLOCKED): отдельное независимое согласование реестра, происхождения сборки и freeze обязательно. Сохранённые draft и raw captures не являются frozen denominator. Отказ до подписи прекращает зависимые этапы.

Раздельная строгая черновая сверка двух уже одобренных по SHA отчётов:

```bash
python3 tools/reconcile_catalog.py --source static.json --runtime snapshot.json \
  --expected-source-sha256 "$ARCHIVE_SHA256" --expected-binary-sha256 "$BINARY_SHA256" \
  --expected-source-report-sha256 "$STATIC_REPORT_SHA256" \
  --expected-runtime-report-sha256 "$RUNTIME_REPORT_SHA256" > draft.json
```

Для неполных либо несовместимых входов только `--diagnostic`, с явными gaps. Вывод никогда не фиксирует denominator. Опциональный JSON `--overrides` задаёт reviewed имя регистрации по независимому сопоставлению runtime ID → {source_id,reason}; cross-operation mapping отвергается.

Content-addressed store (local POSIX, приватные доверенные directories):

```bash
mkdir -m 700 private-objects
python3 tools/evidence_store.py --store private-objects \
  --add reference-archive "$APPROVED_ARCHIVE_SHA256" "$ARCHIVE" \
  --add raw-log "$APPROVED_LOG_SHA256" "$LOG"
```

1–32 объекта каждой партии, каждый ≤256 MiB, суммарно ≤1 GiB. Пустой raw-log допустим, другие роли непустые. Повтор совпавшего объекта не переписывает файл, конфликт отклоняется. Commit marker — manifest, публикуется последним; после сбоя возможны orphan files без manifest. Не считать их квалифицированным набором. Хранение не подтверждает подпись, semantic validity, identity of reviewer/owner or platform. Не использовать недоверенные общие каталоги, где другой процесс с тем же UID может менять данные.

### Первый Rust fixture и независимая baseline проверка

```bash
cargo run --quiet --locked --offline -p fm-foundation --bin fm-make-fixture -- 48000 2 48000 > fixture.wav
python3 tools/reference_bench.py --binary /abs/to/ffmpeg \
  --expected-binary-sha256 "$APPROVED_BINARY_SHA256" --output /path/to/new-bench \
  --fixture-tool /abs/to/fm-make-fixture --fixture-tool-sha256 "$APPROVED_FIXTURE_BINARY_SHA256"
```

Если Rust ещё не собран, benchmark может использовать только отдельный Python-оракул (в отчёте будет помечено). WAV ровно 48 000 stereo sample frames 48 kHz, PCM16LE; конвертация reference в PCM8, все отсчёты сверяются с независимой формулой. Ожидаемые SHA: fixture 62118c276b6cad3f8d192b47ea3dbf837031708e288d5a17885acc29f6625bbd; output decoded PCM8 d315bf2173f376744ff01ddfe2a58f544df15f167767061c5e538f2aa98d89b3. Это тестовый fixture, не production WAV encoder/decoder. 1 предварительный + 10 измеренных запусков, процесс+I/O, не pure DSP. Только smoke на чужой версии с `--allow-mismatch-smoke`, без эталонного результата.

Тесты новых модулей: `python3 -m unittest discover -s tests -p 'test_*.py' -v`. Реальная квалификация FFmpeg 9.1, Rust и GnuPG остаётся блокером.

## R01 preparation — independent native core draft

User requested progress while the development computer is not connected. See ADR-011: limited implementation of source-only, reference-independent core contracts without changing release prerequisites. R00 is still PARTIAL, R01 remains OPEN as a gate, R02 remains OPEN; this is **not** release acceptance.

New `crates/fm-core`, no dependencies and `#![forbid(unsafe_code)]`:
- checked rational media time, timestamp/epoch/stream IDs;
- immutable shared host byte payload and payload-budget accounting;
- encoded packet, stream descriptor, raw/typed metadata with bounded annotation size;
- host RGB24/RGBA/YUV420p8 and PCM16LE mono/stereo frame contract with checked row/sample addressing and nullable PTS;
- codec SPI (no real codec) and lifecycle guard: original ownership preserved on backpressure and rejection; accepted input is the only consumed input; drain versus reset;
- deterministic capability descriptor registry (no built-in implementations or automatically advertised capabilities).

Run on the connected Rust 1.85.1 environment:
```bash
cargo test --workspace --locked --offline
cargo test -p fm-core --locked --offline
```
No claim of compiled Rust or test pass in the current environment. See docs/reports/R01_PREPARATION.md.

### R01 second preparation slice

Added bounded fixed-size BufferPool/BufferWriter, frozen immutable payloads shared with packets and frames, 14 CPU pixel layout descriptors (now used by VideoFrame), 7 sample layout descriptors (not yet generic audio frame conversion), optional frame duration and bounded raw side metadata, epoch-aware sample clock, stream groups/programs/chapters, explicit in-process codec provider factory discovery. No factory is automatically registered, and no new actual codec/converter was implemented. See docs/reports/R01_PREPARATION_02.md. Gate dependencies unchanged; Rust execution remains NOT_RUN until a toolchain is available.

### R01 third preparation slice

AudioFrame now supports raw typed access to seven CPU sample formats in both
planar/interleaved layouts, up to eight explicitly ordered channel positions.
Legacy constructors still use S16LE; no resampling, mixing or decoding is implied.
StreamDesc validates optional typed CodecParams at ingestion; declared stream facts
may exceed the currently implemented host-frame channel count. ContainerDesc
has bounded opaque in-memory attachments. SharedBytes supports budgeted COW and
pool-based COW with no hidden fallback. CodecGuard provides cooperative checked
push/pull and bounded error context, not asynchronous interruption. See
docs/reports/R01_PREPARATION_03.md for current scope and evidence.

### R01 fourth preparation slice

Core now models subtitle text/bitmap/clear cues in Frame, explicit TrackId and
video presentation/HDR metadata; an exact, bounded unit-rate edit list maps
between source and output epochs. Typed provider options are resolved against
immutable per-provider registered schemas before probe/open. The hardware
module is an ownership retirement ledger only: mock-provider tests authored (NOT_RUN),
no real driver is connected. Abnormal owner drop deliberately retains pending
tokens rather than freeing possibly in-use objects; production still requires
bounded recoverable quarantine and verified provider shutdown. See
docs/reports/R01_PREPARATION_04.md.

### R01 fifth preparation slice / connected computer handoff

Added explicit codec intake profiles, aspect geometry, modular timestamp
unwrapping, metadata projection with explicit loss audit, and supervised
hardware retirement recovery. No real GPU/codec provider is registered.
For actual local Rust tests, first select a trusted, already installed
Rust 1.85.1 toolchain (not rustup shims). From the source directory:

```powershell
$bin = "C:\path\to\installed\1.85.1-toolchain\bin"
python tools/qualify_core.py --cargo "$bin\cargo.exe" --rustc "$bin\rustc.exe" --rustdoc "$bin\rustdoc.exe" --out "C:\path\to\new-evidence"
```

Choose a new directory outside the source tree, with an existing parent and
no ancestor Cargo config. The collector uses a fresh Cargo home and an
allowlisted system/linker environment, captures command logs, tool/source hashes,
and checks the aggregate test harness count. Test evidence only; not release
acceptance, and no attempt to install tools or download dependencies. If toolchain
unavailable, no test execution claim. TIMEOUT logs are explicitly unsealed.
Rust source qualification can start before obtaining the exact FFmpeg reference;
formal R00/R01 acceptance remains dependent on the verified signed reference.
See docs/reports/R01_PREPARATION_05.md.

### R01 sixth preparation slice

Expanded CPU video frame storage to 36 layouts (including big-endian,
high-depth YUV/RGB and planar alpha); ordered multi-region RGBA subtitles;
sample-accurate priming/padding trim plans; Catalog now constructs owning
guarded codec sessions using borrowed backend submissions. No real codec,
color transform, or renderer is included.

A source-only handoff is available even without a Rust compiler:
```bash
python3 tools/qualify_core.py --source-plan linux
python3 tools/qualify_core.py --source-plan windows
```
This produces a test suite/name/source-hash plan with NOT_RUN status, not
evidence of a compiled or passing test. See docs/reports/R01_PREPARATION_06.md.

### R01 seventh preparation slice

Added exact signed rational timestamp arithmetic (single final rounding),
audio sample subviews (packed/mono zero-copy; multichannel planar copy only
into explicit pool), explicit track associations, bounded provider declarations,
and local memory budget/pool telemetry. Audio slice refuses ambiguous PTS or
range-dependent side-data transformations. Integration contract now ties trim
plans to actual audio bytes and timestamps. No actual decoder, resampler, muxer,
GPU runtime or global memory telemetry. See docs/reports/R01_PREPARATION_07.md.

### R01 eighth preparation slice

Bounded, allocation-free bit windows over immutable packet payload, with
explicit bit order and zero-copy aligned byte access. Exact channel
permutation creates a borrowed logical audio view; it never rewrites PCM,
mixes speakers or presents a reordered contiguous buffer. New integration
tests bind both contracts to shared and pooled payloads. Compiler and
runtime verification still required; see docs/reports/R01_PREPARATION_08.md.

### R01 ninth preparation slice

Opt-in, versioned Ferrum skip-samples side-data interpretation preserves
raw bytes and unknown reason codes, rejects duplicate or malformed records,
and never trims automatically. Immutable borrowed format declarations
distinguish read, write, transport-seek and timeline-seek, with bounded
canonical suffix/media-type hints. Hints do not probe inputs or register
providers. See docs/reports/R01_PREPARATION_09.md.

### R01 tenth preparation slice

Exact audio PCM storage transpose (planar/interleaved) is now implemented
with an explicit pool, transactional failure, bit-preserving lanes and
no implicit metadata copies. The pairwise continuity classifier checks
stream identity, epoch, sample/storage layout and duration against the
sample span and compares exact rational endpoints, distinguishing gap,
overlap, contiguous and unknown. This prepares reblocking; it is not a
resampler, audio codec, muxer or scheduler.
See docs/reports/R01_PREPARATION_10.md.

### R01 eleventh preparation slice — vertical ownership/SPI contract

The first integrated core-contract route connects bounded packet holding,
exact header timebase conversion, guarded decoder output, stream contract
checks, exact audio join and repack, guarded encoder and bounded output.
Two dedicated integration tests use a small test-only byte transform backend
and verify backpressure, bytes, negative PTS, duration, drain, reset and
error ownership. This is not a production codec or container. The offline
qualification collector now explicitly requires the new integration harness.
See docs/reports/R01_PREPARATION_11.md.

### R01 twelfth preparation slice — all CORE requirements audited

See docs/reports/R01_COMPLETION_MATRIX.md for the source coverage and
remaining gate blockers. Device frames and shared declared-byte budgets,
atomic CPU pool admission, explicit data-track roles, transactional
metadata loss reporting, explicit cadence synthesis, per-node reported
resource events, typed codec guard checks, bounded error chains, and static
versus runtime provider reports are present. No actual provider,
hardware interop, or test run is inferred. R00 PARTIAL and R01 OPEN.

### R01 stabilization checkpoint 13

Corrected the static provider declaration query and added explicit regression
coverage and integration obligations for terminal hardware executor loss.
See docs/reports/R01_PREPARATION_13.md. R01 is not DONE: actual core
qualification and the R00 reference freeze remain pending.

### Isolated R02 preparation (not accepted)

The user-requested first native WAV/PCM vertical slice is developed under
`drafts/r02/` as a separate workspace. See ADR-012,
`drafts/r02/README.md` and `docs/reports/R02_PREPARATION_01.md`. This is
source preparation only; production workspace and gate dependency graph
are unchanged. R00 PARTIAL, R01 OPEN, R02 OPEN.

### First real Linux qualification (supersedes prior Linux NOT_RUN notes)

Rust 1.85.1 obtained from official source and checksum verified. Actual
R01 debug and release tests each passed 237/237 on Linux x86_64 GNU.
The isolated R02 draft passed 30/30 Rust tests and 34 binary CLI checks.
Official signed FFmpeg 9.1 source + content-correlated exact n9.1 commit
are now pinned. Full inventory/profile freeze remains outstanding; no
gate prerequisites or release criteria are changed.
See docs/reports/R01_LINUX_QUALIFICATION_01.md for current evidence.

### R02 typed vertical route checkpoint 02

R02 isolated draft now routes actual native PCM through shared R01
Packet/Frame, registry-selected encode/decode sessions, bounded queues and
exact sample clocks. Optional bandlimited DSP, explicit plan JSON and
aligned block IO are integrated. Actual Linux debug and release each passed
52 tests and 43 CLI checks; final release candidate cross-read 8251 PCM16
sample values in each direction with the built FFmpeg 9.1 profile.
See docs/reports/R02_PREPARATION_02.md. Formal gate statuses unchanged.

### R03 native codec wave 01 (isolated)

`drafts/r03` contains 19 executable native audio codec directions, PCM
stream framing, AAC-LC ADTS parser and executable ASC BSF. The first
Linux wave passed 32 Rust tests and 21 actual FFmpeg 9.1 differential
checks in each debug/release build; exhaustive G.711 comparison and IMA
block-transition checks are retained as evidence. See
docs/reports/R03_PREPARATION_01.md. R03 remains OPEN; all unimplemented
reference rows and prerequisites are unchanged.

### R03 native video/image wave 02 (isolated)

29 executable audio and video/image codec directions now in the draft:
added rawvideo (36 host layouts), PGM, PPM, BMP24, QOI, plus narrow H264
AVCC→Annex B BSF. Current actual Linux debug and release each passed
63 tests and 63 reference checks (21 previous + 42 wave02). Neither
H264 decoding nor full R03 is claimed. See docs/reports/R03_PREPARATION_02.md.

### R03 compressed image/audio wave 03 (isolated)

34 executable codec directions now in the draft: added native PNG/
DEFLATE, FLAC PCM16 frames D/E and IMA WAV encoder. Actual Linux debug
and release each pass 90 Rust tests and 75 differential cases including
previous waves. PNG uses a separately scoped signed-source reference
profile with zlib; no external runtime dependencies in Ferrum.
See docs/reports/R03_PREPARATION_03.md. Full R03 is still open.

### R03 legacy image/audio wave 04 (isolated)

42 executable native codec directions, added MS ADPCM, Targa, opaque
still GIF/LZW, baseline TIFF/PackBits and narrow HEVC BSF. Current Linux
debug/release each pass 117 tests and 85 differential cases against pinned
reference profiles. See docs/reports/R03_PREPARATION_04.md. Full R03 OPEN.

### R03 lossless audio and MPEG/legacy images wave 05 (isolated)

48 native codec directions. Added TTA1 PCM16 mono/stereo D/E, SGI and PCX
Gray8/RGB24 D/E, MPEG Layer III frame parser and scoped MPEG2 dump_extra BSF.
Linux debug/release each 144/144 tests, 98/98 reference cases.
See docs/reports/R03_PREPARATION_05.md and actual evidence. Full R03 OPEN.

### R03 baseline JPEG, lossless ALAC, IMA QT and text subtitles wave 06

60 native codec directions, added JPEG/MJPEG Gray8 and YCbCr
444/422/420, ALAC PCM16 lossless D/E, IMA QuickTime, SubRip/WebVTT and
MOV_TEXT plain timed text. See docs/reports/R03_PREPARATION_06.md.
Full R03 OPEN. No FFmpeg runtime dependency.
Linux debug/release each 170/170 Rust tests, 114/114 scenario checks
(113 prior/reference groups + 1 CLI extent regression).

### R03 mainstream audio decode wave 07 (isolated)

65 native Rust codec operations, including five bounded decoder
directions via exact-pinned vendored Symphonia 0.5.5: MP1/MP2/MP3,
AAC-LC, Vorbis I. AC-3 parser added. See docs/reports/R03_PREPARATION_07.md.
Use offline Cargo from drafts/r03 because its .cargo/config.toml
defines the vendored registry. Full R03 OPEN.
Linux debug/release each 186/186 tests and 129/129 scenario checks.

### R03 video codec wave 08 (isolated)

72 mapped native Rust codec operations, including the first actual AV1 Main
still-picture encoder via pinned rav1e 0.8.1 and bidirectional qtrle, v210,
yuv4, plus progressive MPEG-2 packet framing. No FFmpeg runtime dependency.
Linux debug/release: each 202/202 tests and 164/164 scenario checks.
AV1 inter-frame encoding/decoding and the full R03 gate remain OPEN.
See [R03 Wave08 report](docs/reports/R03_PREPARATION_08.md), reference profiles
and exact candidate evidence in docs/reports/evidence/R03_LINUX_WAVE08.

### R03 mainstream codec wave 09 (isolated)

77 distinct mapped codec directions / 78 registered bounded profiles.
Added actual H264 constrained Baseline independent IDR encode/decode,
Opus CELT mono decode, WebP VP8L lossless encode/decode, and a real fixed 25fps
bounded AV1 I/P sequence profile. Linux debug/release each 217 tests and
208 scenario checks (205 grouped + 3 separately logged rejections).
Complete inter-frame AVC, AV1 decode, stereo Opus and the full R03 gate
remain OPEN. See [Wave09 report](docs/reports/R03_PREPARATION_09.md).

### R03 mainstream codec wave 10 (isolated)

82 distinct mapped native Rust codec directions / 83 registered profiles.
Added actual HEVC Main independent IDR decode, VP9 Profile 0 independent
keyframe encode/decode, finite CBR MP3 and high-target-bitrate AAC-LC
encoding with explicit priming, and MPEG Audio Layer I/II frame parsing.
Linux debug/release each 232/232 tests and 257/257 scenario checks
(250 grouped + seven separately logged fail-closed cases). Full R03 OPEN.
See [Wave10 report](docs/reports/R03_PREPARATION_10.md).

### R03 mainstream codec wave 11 (isolated)

87 distinct mapped native Rust codec directions / 89 registered profiles.
Added actual AV1 Main reduced-still decode, persistent H264 Constrained
Baseline I/P encoding, direct VP8 keyframe decode, legacy FFV1 lossless
encode/decode, mono/stereo Opus CELT encode and zero-copy VP9 superframe
splitting. Linux debug/release each 247/247 tests and 313/313 scenario checks
(299 grouped + 14 separately reported rejections). Full R03 OPEN.
See [Wave11 report](docs/reports/R03_PREPARATION_11.md).

### R03 mainstream codec wave 12 (isolated)

93 distinct mapped native Rust codec directions / 98 registered profiles.
Added actual persistent AVC I/P decode, VP9 I/P encode/decode, native MPEG-1/2
independent I-picture encode, AC-3/E-AC-3 decode/encode (AC-3 encoder mono
only), and aligned AVC AU framing. Linux debug/release each 263/263 Rust
tests and 393/393 scenario checks (345 grouped + 48 separate rejections).
Full R03 OPEN. See [Wave12 report](docs/reports/R03_PREPARATION_12.md).

### R03 mainstream codec wave 13 (isolated)

117 distinct mapped native Rust codec directions / 125 registered profiles.
Added persistent HEVC/AV1/VP8 I/P decoding, native MPEG1/2 limited I-frame
decoding, ten additional PCM wire formats in both directions, PAM, simple
lossy WebP, progressive grayscale JPEG, AVC Main/High CABAC IDR and E-AC-3
framing. Linux debug/release each 288/288 Rust tests and 494/494 scenario
checks (427 grouped + 67 separate rejections), plus nested negative checks.
Full R03 OPEN. See [Wave13 report](docs/reports/R03_PREPARATION_13.md).

### R03 mainstream codec wave 14 (isolated)

126 distinct mapped native Rust codec directions / 134 registered profiles.
Added signed PCM8 and PCM64 LE/BE, Yamaha ADPCM, IMA DK4 decode,
10-bit AV1 still and persistent I/P decode, persistent H.264 Main/High CABAC,
progressive color JPEG, and bounded HEVC Annex-B framing.
Linux debug/release each 299/299 Rust tests and 574/574 scenario checks
(485 grouped + 89 separate rejections), plus nested negative checks.
Core and R02 regressions passed separately. Full R03 OPEN.
See [Wave14 report](docs/reports/R03_PREPARATION_14.md).

### R03 mainstream codec wave 15 (isolated)

142 distinct mapped native Rust codec directions / 150 registered profiles.
Added five planar PCM wire formats in both directions, PBM, XBM, Sun Raster,
HEVC Main10 still and persistent I/P decode, and the complete MPEG-1/2
table-zero AC VLC set in the bounded intra decoder. Full R03 OPEN.
See [Wave15 report](docs/reports/R03_PREPARATION_15.md).
Linux debug/release each 310/310 Rust tests and 687/687 scenario checks
(563 grouped + 124 separate rejections); independent review passed.

### R03 mainstream codec wave 16 (isolated)

149 distinct mapped native Rust codec directions / 157 registered profiles.
Added ten-bit AV1 still and persistent I/P encoding, HEVC Main/Main10
conformance cropping, MPEG-2 full table-one intra VLC support, XWD,
PGMYUV, DAUD PCM and VIDC PCM decode. Full R03 OPEN.
See [Wave16 report](docs/reports/R03_PREPARATION_16.md).
Linux debug/release each 319/319 Rust tests and 787/787 scenario checks
(619 grouped + 168 separate rejections); independent review passed.

### R03 mainstream codec wave 17 (isolated)

149 distinct mapped native Rust codec directions / 157 registered profiles
(unchanged counts; expanded existing profiles). Added HEVC periodic closed
GOP and Main10 framing, VP9 Profile 2 10/12-bit decode, FLAC/ALAC 24-bit,
MPEG-2 linear/nonlinear quantizer updates, PNG/PNM 16-bit, and BMP Gray8.
Full R03 OPEN. See [Wave17 report](docs/reports/R03_PREPARATION_17.md).
Linux debug/release each 326/326 Rust tests and 949/949 scenario checks
(741 grouped + 208 separate rejections); independent review passed.

### R03 mainstream codec wave 18 (isolated)

157 distinct mapped native Rust codec directions / 165 registered profiles.
Added IMA AMV and ALP D/E, RFC4175 bitpacked D/E and raw UTF-8 subtitle D/E.
Extended AVC CABAC framing, VP9 profile 1/3 chroma decoding, intra MPEG-2
alternate scan and field DCT (woven raster only), and 16-bit TIFF.
Full R03 OPEN. See [Wave18 report](docs/reports/R03_PREPARATION_18.md).
Linux debug/release each 335/335 Rust tests and 1,101/1,101 scenario checks
(857 grouped + 244 separate rejections); independent review passed.

### R03 mainstream codec wave 19 (isolated)

159 distinct mapped native Rust codec directions / 167 registered profiles.
Added Westwood IMA D/E; expanded AVC CABAC crop, AV1 High 4:4:4 D/E,
VP9 Profile 3 10-bit 4:2:2 decode, FLAC32, TIFF straight-alpha and indexed
PNG decode. MPEG-1/2 motion-only I/P whole-sequence native helper (not a
persistent provider). Full R03 OPEN. See [Wave19 report](docs/reports/R03_PREPARATION_19.md).
Linux debug/release each 343/343 Rust tests and 1,238/1,238 scenario checks
(949 grouped + 289 separate rejections); independent review passed.

### R03 mainstream codec wave 20 (isolated)

164 distinct mapped native Rust codec directions / 174 registered profiles.
Added IMA APM D/E, SMJPEG IMA decode and WBMP D/E; registered bounded
motion-only MPEG-1/2 streaming I/P decode with lifecycle/timing;
extended AVC weighted P, AV1 Gray8 D/E and Professional high-depth encode,
and BMP indexed/RLE8 decode. Full R03 OPEN.
See [Wave20 report](docs/reports/R03_PREPARATION_20.md).
Linux debug/release each 355/355 Rust tests and 1,409/1,409 scenario checks
(1,044 grouped + 365 separate rejections); independent review passed.

### R03 mainstream codec wave 21 (isolated)

167 distinct mapped native Rust codec directions / 178 registered profiles.
Added IMA OKI, Creative CT and XPM decode; expanded registered MPEG-1/2
I/P residual/intra refresh, AVC Main/High multislice, bounded AV1
Professional D, explicit adaptive-lossless BMP encode.
Two exact local dependency patches verified from preserved pristine sources;
no new third-party package/version. Full R03 OPEN.
See [Wave21 report](docs/reports/R03_PREPARATION_21.md).
Linux debug/release each 364/364 Rust tests and 1,594/1,594 scenario checks
(1,162 grouped + 432 separate rejections); independent review passed.

### R03 mainstream codec wave 22 (isolated)

172 distinct mapped native Rust codec directions / 183 registered profiles.
Added Alias PIX/VBN RAW D/E and IMA ISS mono D, expanded AVC two-reference
I/P, MPEG wider motion vectors, AV1 Gray8 odd geometry and bounded short
stereo Opus CELT. Longer stereo durations and out-of-frame MPEG motion
remain unsupported. Full R03 OPEN.
See [Wave22 report](docs/reports/R03_PREPARATION_22.md).
Linux debug/release each 372/372 Rust tests and 1,681/1,681 scenario checks
(1,223 grouped + 458 separate rejections); independent review passed.

### R03 mainstream codec wave 23 (isolated)

177 distinct mapped native Rust codec directions / 188 registered profiles.
Added DPX D/E, v210x D, ADPCM 4XM/IMA Acorn D; expanded AVC two-reference
weighted first/default-second P, MPEG closed GOP renewal and AV1
Gray10/12 still/I/P; 38 rawvideo layouts. Exact patch replay preserved.
Full R03 OPEN. See [Wave23 report](docs/reports/R03_PREPARATION_23.md).
Linux debug/release each 378/378 Rust tests and 1,829/1,829 scenario checks
(1,321 grouped + 508 separate rejections); independent review passed.
Core and R02 separate full regression also passed.

### R03 mainstream codec wave 24 (isolated)

183 distinct mapped native Rust codec directions / 194 registered profiles.
Added FITS/AVUI D/E and IMA SSI/CRYO APC D; expanded AVC smart weighted P,
MPEG partial macroblock extents, ALAC32 mono D and six AV1 odd chroma
still D/E plus sequence D profiles. Odd chroma sequence encode remains
unsupported due observed distortion. Full R03 OPEN.
See [Wave24 report](docs/reports/R03_PREPARATION_24.md).
Linux debug/release each 388/388 Rust tests and 2,128/2,128 scenario checks
(1,525 grouped + 603 separate rejections); independent review passed.

### R03 mainstream parser and BSF wave 25 (isolated)

183 distinct mapped codec directions / 194 codec profiles unchanged;
13 parser and 9 BSF registrations. Added bounded AV1, VP8, VP9, MPEG-4
Part 2, H.263, DTS Core and Opus parsers; AVC/HEVC extradata extraction,
chomp, remove_extra and AV1 temporal-delimiter BSFs.
Linux debug/release each 411/411 tests and 2,328/2,328 scenario checks
(1,665 grouped + 663 separate rejections). Independent review passed.
Full R03 OPEN. See [Wave25 report](docs/reports/R03_PREPARATION_25.md).

### R03 mainstream codec wave 26 (isolated)

190 distinct mapped native Rust codec directions / 202 registered profiles;
13 parser and 12 BSF registrations. Added bounded WavPack PCM16 D/E,
MPEG-4 Part 2 I-picture D/E, H.263 baseline I-picture D/E and VP8 intra
encode; AVC Main/High B-picture display reorder and three BSF operations.
Four exact MIT codec packages, pinned MSRV and offline admission.
Linux debug/release each 423/423 tests and 2,630/2,630 scenario checks
(1,902 grouped + 728 separate rejections); independent review PASS.
Full R03 OPEN. See [Wave26 report](docs/reports/R03_PREPARATION_26.md).

### R03 mainstream codec wave 27 (isolated)

192 distinct mapped native Rust codec directions / 206 registered profiles;
13 parser and 15 BSF registrations. Added bounded HEVC Main IDR encode,
APE v3990 Fast PCM16 decode, H263 baseline I/P decode and VP8 GOP8 I/P
encode; plain MOV subtitle framing and MPEG2 DAR BSFs. Two exact MIT
codec sources, pinned Rust MSRV and offline admission. Linux debug/release
each 429/429 tests and 2,715/2,715 scenario checks (1,945 grouped + 770
separate rejections); independent review PASS. Full R03 OPEN.
See [Wave27 report](docs/reports/R03_PREPARATION_27.md).

### R03 mainstream codec wave 28 (isolated)

195 distinct mapped native Rust codec directions / 211 registered profiles;
13 parser and 16 BSF registrations. Added bounded DTS Core decode, Theora
intra encode and I/P decode, HEVC Main I/P encode, MPEG4 Part2 I/P decode,
and PCM rechunk BSF. Two exact MIT source admissions, unchanged prior lock
graph. Linux debug/release each 435/435 tests, 2,886/2,886 scenario checks
(2,063 grouped + 823 separate rejections); independent review PASS.
Full R03 OPEN. See [Wave28 report](docs/reports/R03_PREPARATION_28.md).

### R03 mainstream codec wave 29 (isolated)

198 distinct mapped native Rust codec directions / 215 registered profiles;
13 parser and 18 BSF registrations. Added bounded VVC independent 10-bit
IDR encode, Vorbis I whole-stream encode and DTS Core raw encode; expanded
HEVC Main10 still and Theora GOP8 inter encode; Opus gain and VP9 color BSFs.
Four exact MIT source admissions, unchanged prior lock graph. Linux
debug/release each 446/446 tests, 3,001/3,001 scenario checks (2,144 grouped
+ 857 separate rejections); independent review PASS. Full R03 OPEN.
See [Wave29 report](docs/reports/R03_PREPARATION_29.md).

### R03 mainstream codec wave 30 (isolated)

199 distinct mapped native Rust codec directions / 218 registered profiles;
15 parser and 19 BSF registrations. Added bounded VVC canonical IDR decode
and VVC AU parser, MLP/TrueHD framing (one parser with alias), MPEG4 and
AV1 GOP8 inter/hidden-reference encoder profiles, and VP9 superframe merge.
No dependency changes. Linux debug/release each 457/457 Rust tests,
3,086/3,086 scenario checks (2,180 grouped + 906 separate rejections);
independent review PASS. Full R03 OPEN.
See [Wave30 report](docs/reports/R03_PREPARATION_30.md).

### R03 mainstream and professional codec wave 31 (isolated)

201 distinct mapped native Rust codec directions / 223 registered profiles;
17 parser and 20 BSF registrations. Added bounded ProRes progressive 422
10-bit D/E, AV1 hierarchical hidden-reference decode, extended VVC IDR
D/E, FLAC/Vorbis parsers and MPEG4 packed B unpack. One exact MIT source
admission. Linux debug/release each 466/466 Rust tests, 3,167/3,167 checks
(2,214 grouped + 953 rejections); independent review PASS in scoped tests.
Existing broader FLAC decoder partition bug identified for next fix.
Full R03 OPEN. See [Wave31 report](docs/reports/R03_PREPARATION_31.md).

### R03 mainstream and professional codec wave 32 (isolated)

205 distinct mapped native Rust codec directions / 230 registered profiles;
18 parser and 21 BSF registrations. Corrected FLAC interoperability
with the FFmpeg-generated empty first residual partition (not strict
RFC9639), added H.261 QCIF/CIF intra and raw lossless JPEG2000 D/E,
HEVC/MPEG4 B-frame and VP9 temporal ALTREF/show-existing decoders,
ProRes parser/color metadata BSF. Two exact MIT source admissions.
Linux debug/release each 474/474 Rust tests, 3,317/3,317 checks
(2,288 grouped + 1,029 rejections); independent review PASS in scoped tests.
Full R03 OPEN. See [Wave32 report](docs/reports/R03_PREPARATION_32.md).

### R03 mainstream and professional codec wave 33 (isolated)

206 distinct mapped native Rust codec directions / 234 registered profiles;
20 parser and 21 BSF registrations. Added GSM full-rate raw E, 3–8-channel
FLAC D/E 16/24/32-bit, H263 GOP8 P encode, HEVC Main10 B decode, AV1 Main10
hierarchical encode, H261 and JPEG2000 elementary parsers. One exact MIT
source admission. Linux debug/release each 483/483 Rust tests,
3,532/3,532 checks (2,402 grouped + 1,130 rejections); independent review PASS
in scoped tests. Full R03 OPEN. See [Wave33 report](docs/reports/R03_PREPARATION_33.md).

### R03 mainstream and professional codec wave 34 (isolated)

208 distinct mapped native Rust codec directions / 241 registered profiles;
21 parser and 22 BSF registrations. Added named GSM FR libgsm-compatible
D (internal FFmpeg parity explicitly unqualified), PSX mono flag-zero D,
H261 GOP8 I/P E, HEVC Main/Main10 B-pyramid D, AV1 Main10 hierarchical
D, VP9 Profile2 temporal D, GSM parser and single-record JPEGAPP BSF.
No dependency changes. Linux debug/release each 492/492 Rust tests,
3,720/3,720 checks (2,484 grouped + 1,236 rejections); independent review
PASS in scoped tests. Full R03 OPEN.
See [Wave34 report](docs/reports/R03_PREPARATION_34.md).

### R03 mainstream and professional codec wave 35 (isolated)

209 mapped FFmpeg codec directions / 248 registered native profiles
(210 distinct native directions including PSX E extension), 22 parser
and 23 BSF registrations. Added canonical CD-XA decode, native PSX E
extension, H.261 I/P decode, HEVC weighted multi-reference Main/Main10
I/P decode, VP9 temporal 42210/42012/44412 decode, MJPEG baseline parser
and abbreviated AVI1 mjpeg2jpeg BSF. No dependency changes.
Linux debug/release each 500/500 Rust tests, 3,953/3,953 checks
(2,584 grouped + 1,369 rejections); independent review PASS in scoped tests.
Full R03 OPEN. See [Wave35 report](docs/reports/R03_PREPARATION_35.md).

### R03 mainstream and professional codec wave 36 (isolated)

209 mapped FFmpeg codec directions / 251 registered native profiles
(210 distinct native directions including PSX E extension), 23 parser
and 23 BSF registrations. Added multichannel ALAC and WavPack D/E,
MPEG4 ASP QPEL I/P/B decode, VP9 Profile1 4228/4448 temporal decode and
SBC elementary framing. No dependency changes. Linux debug/release each
501/501 Rust tests, 4,120/4,120 checks (2,674 grouped + 1,446 rejections);
independent review PASS in scoped tests. Full R03 OPEN.
See [Wave36 report](docs/reports/R03_PREPARATION_36.md).

### R03 mainstream and professional codec wave 37 (isolated)

209 mapped FFmpeg codec directions / 254 registered native profiles
(210 distinct native directions including PSX E extension), 23 parser
and 24 BSF registrations. Added ALAC PCM32 surround D, WavPack S24 D/E,
MPEG4 ASP default quantization matrix I/P/B decode, AV1 High YUV444p8
hierarchical temporal D/E and MJPEG-A header-insertion BSF. No dependency
changes. Linux debug/release each 502/502 Rust tests, 4,385/4,385 checks
(2,802 grouped + 1,583 rejections); independent review PASS in scoped
checks. Full R03 OPEN. See [Wave37 report](docs/reports/R03_PREPARATION_37.md).

### R03 mainstream and professional codec wave 38 (isolated)

217 mapped FFmpeg codec directions / 264 registered native profiles
(218 distinct native directions including PSX E extension), 23 parser
and 24 BSF registrations. Added native ADPCM SWF, ADPCM ADX, ASS event
and Cinepak intra D/E (+8 directions), AV1 Professional 42210 hierarchical
D/E. One MIT archive admitted. Linux debug/release each 507/507 Rust tests,
4,563/4,563 checks (2,875 grouped + 1,688 rejections); independent review
PASS in scoped checks. Full R03 OPEN.
See [Wave38 report](docs/reports/R03_PREPARATION_38.md).

### R03 mainstream and professional codec wave 39 (isolated)

223 mapped FFmpeg codec directions / 274 registered native profiles
(224 distinct native directions including PSX E extension), 23 parser
and 24 BSF registrations. Added native ARGO D/E, IMA DK3 stereo D,
MS Video1 RGB555 intra D/E and elementary TTML E (+6 directions),
AV1 Professional 42012/44412 hierarchical D/E. No dependency changes.
Linux debug/release each 512/512 Rust tests, 4,788/4,788 checks
(2,988 grouped + 1,800 rejections); independent review PASS in scoped
checks. Full R03 OPEN. See [Wave39 report](docs/reports/R03_PREPARATION_39.md).

### R03 mainstream and professional codec wave 40 (isolated)

228 mapped FFmpeg codec directions / 285 registered native profiles
(229 distinct native directions including PSX E extension), 23 parser
and 24 BSF registrations. Added ADPCM IMA SSI E, AFC stereo D,
MS RLE8 intra D/E and MicroDVD D (+5 directions), AV1 monochrome
Gray8/Gray10/Gray12 hierarchical D/E. No dependency changes.
Linux debug/release each 517/517 Rust tests, 5,041/5,041 checks
(3,082 grouped + 1,959 rejections); independent review PASS in scoped
checks. Full R03 OPEN. See [Wave40 report](docs/reports/R03_PREPARATION_40.md).

### R03 mainstream and professional codec wave 41 (isolated)

233 mapped FFmpeg codec directions / 291 registered native profiles
(234 distinct native directions including PSX E extension), 24 parser
and 24 BSF registrations. Added ADPCM AICA/THP/THP_LE D,
RPZA intra D/E (+5 directions), DVD SPU framing and FFV1 configured v3
single-slice CRC D. Existing FFV1 patch hardened with independent pristine
replay; no dependency lock change. Linux debug/release each 523/523 Rust
tests, 5,458/5,458 checks (3,293 grouped + 2,165 rejections); independent
review PASS in scoped checks. Full R03 OPEN.
See [Wave41 report](docs/reports/R03_PREPARATION_41.md).

### R03 mainstream and professional codec wave 42 (isolated)

238 mapped FFmpeg codec directions / 297 registered native profiles
(239 distinct native directions including PSX E extension), 25 parser
and 24 BSF registrations. Added ADPCM DTK/IMA EA EACS/SEAD D,
QuickTime Graphics SMC intra D/E (+5 directions), DVB subtitle framing
and configured FFV1 v3 restricted E. No dependency or backend patch change.
Linux debug/release each 529/529 Rust tests, 5,950/5,950 checks
(3,582 grouped + 2,368 rejections); independent review PASS in scoped
checks. Full R03 OPEN. See [Wave42 report](docs/reports/R03_PREPARATION_42.md).

### R03 mainstream and professional codec wave 43 (isolated)

244 mapped FFmpeg codec directions / 305 registered native profiles
(245 distinct native directions including PSX E extension), 25 parser
and 24 BSF registrations. Added native HuffYUV v2 left YUV422P8 D/E,
ADPCM EA MAXIS XA D, SubViewer/MPL2/PJS D (+6 directions), configured
FFV1 v3 422p10 D/E, and WavPack full S32LE D/E within existing row.
No dependency lock changes; FFV1 patch independently replayed.
Linux debug/release each 534/534 Rust tests, 6,415/6,415 checks
(3,729 grouped + 2,686 rejections); independent review PASS in scoped
checks. Full R03 OPEN. See [Wave43 report](docs/reports/R03_PREPARATION_43.md).

### MP4 clip draft profile (R04 / CLI, Linux-qualified slice)

Native seekable, non-fragmented MP4 stream-copy clip with one AVC `avc1`
or HEVC `hvc1` video track and optional AAC-LC audio. No FFmpeg runtime.
This narrow profile is outside full R04/R09 acceptance; other gates unchanged.

```sh
cd drafts/r02
cargo build --release --locked --offline --bin rffmpeg
./target/release/rffmpeg clip -i input.mp4 --start-ms 3200 --duration-ms 20000 --allow-metadata-loss clip.mp4
```

The requested visible timeline uses edit lists and preceding verified IDR
preroll, not arbitrary frame-exact cutting by re-encoding. Metadata loss
requires opt-in; the existing destination and input are never overwritten.
Five synthetic 20-second AVC/HEVC AAC profiles, eight rejects, 63/63 tests
and 43 WAV regression checks each in debug/release. Independent: eight clips,
14 rejects and eight no-clobber replays. Windows/macOS/mobile NOT_RUN.
See [MP4 clip qualification](docs/reports/MP4_CLIP_PREPARATION_01.md).

### R03 mainstream and professional codec wave 44 (isolated)

250 mapped FFmpeg codec directions / 315 registered native profiles
(251 distinct native directions including PSX E extension), 25 parser
and 24 BSF registrations. Added FFVHuff v2/v3 8-bit left D/E, EA XAS D,
SubViewer1/VPlayer/Spruce STL D (+6 directions), FFV1 v3 42010/44416 D/E,
WavPack full S32LE surround D/E. No dependency lock change; FFV1 patch
independently replayed. Prior MP4 clip draft preserved. Linux debug/release
each 538/538 Rust tests, 7,416/7,416 checks (3,964 grouped + 3,452 rejections);
independent review PASS in scoped checks. Full R03 OPEN.
See [Wave44 report](docs/reports/R03_PREPARATION_44.md).

### R03 mainstream and professional codec wave 45 (isolated)

251 mapped FFmpeg codec directions / 320 registered native profiles
(252 distinct native directions including PSX E extension), 25 parser
and 25 BSF registrations. Added IMA DAT4 D (+1 direction), FFVHuff
10-bit D/E, FFV1 v3 2x2 raster D/E, WavPack 6.1/7.1 PCM16/24/32 D/E
and AV1 frame_merge BSF. No dependency lock change; FFV1 patch independently
replayed. MP4 clip draft preserved. Linux debug/release each 543/543 Rust
tests, 8,509/8,509 checks (4,129 grouped + 4,380 rejections); independent
review PASS in scoped checks. Full R03 OPEN.
See [Wave45 report](docs/reports/R03_PREPARATION_45.md).

### R03 mainstream and professional codec wave 46 (isolated)

254 mapped FFmpeg codec directions / 329 registered native profiles
(255 distinct native directions including PSX E extension), 25 parser
and 26 BSF registrations. Added IMA CUNNING D and ZMBV BGRX independent
keyframe D/E (+3 directions), FFV1 v3 2x2 high-bit raster D/E, bounded
WavPack F32LE mono/stereo D/E, and AV1 frame_split BSF. No dependency lock
change; FFV1 patch independently replayed and supplemental signed FFmpeg
9.1 oracle verified. MP4 clip draft preserved. Linux debug/release each
548/548 Rust tests, 9,250/9,250 checks (4,278 grouped + 4,972 rejections);
independent review PASS in scoped checks. Full R03 OPEN.
See [Wave46 report](docs/reports/R03_PREPARATION_46.md).

### R03 mainstream and professional codec wave 47 (isolated)

257 mapped FFmpeg codec directions / 338 registered native profiles
(258 distinct native directions including PSX E extension), 25 parser
and 27 BSF registrations. Added three SBPro ADPCM D directions, real
temporal ZMBV D/E, FFV1 v3 2x2 RGB24/RGBA8 raster D/E, bounded canonical
surround WavPack F32LE D/E, and IMX KLV header BSF. No dependency lock
change; FFV1 patch independently replayed. MP4 clip draft preserved.
Linux debug/release each 552/552 Rust tests, 11,718/11,718 checks
(4,528 grouped + 7,190 rejections); independent review PASS in scoped
checks. Full R03 OPEN.
See [Wave47 report](docs/reports/R03_PREPARATION_47.md).

### R03 mainstream and professional codec wave 48 (isolated)

260 mapped FFmpeg codec directions / 345 registered native profiles
(261 distinct native directions including PSX E extension), 25 parser
and 28 BSF registrations. Added EA R1/R2/R3 ADPCM D, FFVHuff gradient D/E,
bounded ProRes 4:4:4 12-bit no-alpha D/E, WavPack low-anchor FLOAT_DATA
interoperability (34 previous valid rejects recovered), and PGS merge BSF.
No dependency lock or patch change, MP4 clip draft preserved. Linux
debug/release each 560/560 Rust tests, 13,144/13,144 checks
(5,111 grouped + 8,033 rejections); independent review PASS in scoped
checks. Full R03 OPEN.
See [Wave48 report](docs/reports/R03_PREPARATION_48.md).

### R03 mainstream and professional codec wave 49 (isolated)

264 mapped FFmpeg codec directions / 351 registered native profiles
(265 distinct native directions including PSX E extension), 25 parser
and 28 BSF registrations. Added UtVideo single-slice YUV8 D/E, classic
EA ADPCM D, PGS grayscale bitmap D (+4 directions), APE3990 all five
compression modes and 8/16/24-bit D, and ProRes 4444 alpha16 D/E.
No dependency lock or patch change, MP4 clip draft preserved. Linux
debug/release each 568/568 Rust tests, 14,281/14,281 checks
(5,504 grouped + 8,777 rejections); independent review PASS in scoped
checks. Full R03 OPEN.
See [Wave49 report](docs/reports/R03_PREPARATION_49.md).

### R03 mainstream and professional codec wave 50 (isolated)

265 mapped FFmpeg codec directions / 356 registered native profiles
(266 distinct native directions including PSX E extension), 25 parser
and 28 BSF registrations. Added Zork ADPCM D, actual HEVC Main
hierarchical B-frame E, multislice/RGB/RGBA UtVideo D/E, canonical
ALAC 7.1(wide) (named FLC/FRC speakers), and PGS color/alpha decode.
No dependency lock or patch change, shared-core 238/238 and R02
63/63 tests in both profiles; WAV and MP4 clip regressions PASS.
Linux debug/release each 574/574 R03 Rust tests, 14,685/14,685 checks
(5,739 grouped + 8,946 rejections); independent review PASS in scoped
checks. Full R03 OPEN.
See [Wave50 report](docs/reports/R03_PREPARATION_50.md).

### R03 mainstream and professional codec wave 51 (isolated)

268 mapped FFmpeg codec directions / 360 registered native profiles
(269 distinct native directions including PSX E extension), 25 parser
and 28 BSF. Added SDX2 DPCM, MSZH stored/LZ and SAMI D (+3 directions),
HEVC Main hierarchical closed mini-GOP8 E, high-resolution APE3990
and 73,728-block packets. No dependency lock or patch change, shared
core and MP4 clip draft unchanged. Linux debug/release each 583/583
Rust tests, 15,041/15,041 checks (5,953 grouped + 9,088 rejections);
independent review PASS in scoped checks. Full R03 OPEN.
See [Wave51 report](docs/reports/R03_PREPARATION_51.md).

### R03 mainstream and professional codec wave 52 (isolated)

274 mapped FFmpeg codec directions / 368 registered native profiles
(275 unique native directions including PSX E extension), 25 parser
and 28 BSF. RoQ DPCM and RealText D, r210/r10k packed RGB10 D/E
(+6 directions), AAC-LC E 32/64/88.2/96kHz and HEVC Main/Main10
hierarchical GOP4 D. No dependency or patch changes; prior MP4 clip
unchanged. Linux debug/release each 588/588 Rust tests, 15,536/15,536
checks (6,089 groups + 9,447 rejections); independent review PASS
in scoped checks. Full R03 OPEN.
See [Wave52 report](docs/reports/R03_PREPARATION_52.md).

### R03 mainstream and professional codec wave 53 (isolated)

278 mapped FFmpeg codec directions / 374 registered native profiles
(279 unique native directions including PSX E extension), 25 parser
and 29 BSF. RoQ DPCM E, AVrp D/E, 012v D (+4 directions), MP3
32kHz CBR128 E, HEVC Main/Main10 closed GOP8 single-midpoint B-pyramid
D, VVC metadata AUD BSF (+1). No dependency or patch changes; prior
MP4 clip unchanged. Linux debug/release each 594/594 Rust tests,
16,079/16,079 checks (6,258 groups + 9,821 separately counted rejects);
independent review PASS in scoped checks. Full R03 OPEN.
See [Wave53 report](docs/reports/R03_PREPARATION_53.md).

### R03 mainstream and professional codec wave 54 (isolated)

283 mapped FFmpeg codec directions / 380 registered native profiles
(284 unique native directions including PSX E extension), 25 parser
and 30 BSF. DFPWM1a and Y41P D/E, CLJR D (+5 directions), native
YUV411P8, all 13 AAC-LC standard sample clocks E, fully dyadic HEVC
Main GOP8 D, VVC mp4toannexb BSF (+1). No dependency or patch changes.
Core/R02 regression 238+63 tests, WAV43 and MP4 5+8 each passed.
Linux debug/release each 601/601 R03 Rust tests, 16,765/16,765 checks
(6,401 groups + 10,364 separately counted rejects); independent audit
PASS in scoped checks. Full R03 OPEN.
See [Wave54 report](docs/reports/R03_PREPARATION_54.md).

### R03 mainstream and professional codec wave 55 (isolated)

286 mapped FFmpeg codec directions / 384 registered native profiles
(287 unique native directions including PSX E extension), 25 parser
and 31 BSF. SMPTE 302M D/E and CLJR E (+3 directions), DTS Core D/E
24/32kHz, AVC High CABAC GOP8 I/P encode, fixed affine setts BSF (+1).
No dependency/core/patch changes, prior MP4 clip unchanged. Linux debug/
release each 611/611 R03 Rust tests, 17,037/17,037 checks (6,505 groups
+10,532 separately counted rejects); independent audit PASS in scoped
checks. Full R03 OPEN.
See [Wave55 report](docs/reports/R03_PREPARATION_55.md).

### R03 mainstream and professional codec wave 56 (isolated)

288 mapped FFmpeg codec directions / 389 registered native profiles
(289 unique native directions including PSX E extension), 25 parser
and 32 BSF. Fraps v0/v1 and CYUV D (+2 directions), SMPTE 302M
20/24bit D/E, named DTS Core quad(side)48kHz and 5.0(side)32kHz D/E,
AVC High CABAC closed B1 GOP E and trim BSF (+1). No dependency/core/
patch changes; prior MP4 clip unchanged. Linux debug/release each
619/619 R03 Rust tests, 17,575/17,575 checks (6,681 groups +10,894
separately counted rejects); independent audit PASS in scoped checks.
Full R03 OPEN.
See [Wave56 report](docs/reports/R03_PREPARATION_56.md).

### R03 mainstream and professional codec wave 57 (isolated)

289 mapped FFmpeg codec directions / 391 registered native profiles
(290 unique native directions including PSX E extension), 25 parser
and 33 BSF. CBD2 DPCM D (+1 direction), DTS Core quad(side)32kHz D/E,
AVC Main CABAC B2 E, E-AC-3 core BSF (+1). QTRLE temporal direct
module/fixture D qualified, not registered provider. No dependency/
core/patch changes; prior MP4 clip unchanged. Linux debug/release each
625/625 R03 Rust tests, 17,855/17,855 checks (6,770 groups +11,085
separately counted rejects); independent audit PASS in scoped checks.
Full R03 OPEN.
See [Wave57 report](docs/reports/R03_PREPARATION_57.md).

### R03 mainstream and professional codec wave 58 (isolated)

290 mapped FFmpeg codec directions / 394 registered native profiles
(291 unique native directions including PSX E extension), 25 parser
and 34 BSF. DERF DPCM D (+1 direction), AC3/EAC3 32/44.1kHz D,
QTRLE temporal registered NativeRust provider, AVC High CABAC B2
multi-GOP7 E, DTS Core extraction BSF (+1). No dependency/core/patch
changes; prior MP4 clip unchanged. Linux debug/release each 629/629
R03 Rust tests, 18,155/18,155 checks (6,834 groups +11,321 separately
counted rejects); independent audit PASS in scoped checks. Full R03 OPEN.
See [Wave58 report](docs/reports/R03_PREPARATION_58.md).

### R03 mainstream and professional codec wave 59 (isolated)

291 mapped FFmpeg codec directions / 397 registered native profiles
(292 unique native directions including PSX E extension), 26 parser
and 34 BSF. Interplay DPCM D (+1 direction), AC3 mono / EAC3
mono/stereo 32/44.1kHz E, registered QTRLE temporal E, AVC Main CABAC
B2 multi-GOP7 E, PNG structural parser (+1). No dependency/core/patch
changes; prior MP4 clip unchanged. Linux debug/release each 634/634
R03 Rust tests, 18,563/18,563 checks (7,027 groups +11,536 separately
counted rejects); independent audit PASS in scoped checks. Full R03 OPEN.
See [Wave59 report](docs/reports/R03_PREPARATION_59.md).

### R03 mainstream and professional codec wave 60 (isolated)

293 mapped FFmpeg codec directions / 400 registered native profiles
(294 unique native directions including PSX E extension), 27 parser
and 34 BSF. WADY DPCM and CamStudio CSCD LZO1X D (+2 directions),
AC3/EAC3 48kHz named 5.0/5.1(side) D, AVC Main/High CABAC B2 reorder D,
AAC LATM/LOAS structural parser (+1). No dependency/core/patch
changes; prior MP4 clip unchanged. Linux debug/release each 643/643
R03 Rust tests, 19,125/19,125 checks (7,239 groups +11,886 separately
counted rejects); independent audit PASS in scoped checks. Full R03 OPEN.
See [Wave60 report](docs/reports/R03_PREPARATION_60.md).

### R03 mainstream and professional codec wave 61 (isolated)

294 mapped FFmpeg codec directions / 403 registered native profiles
(295 unique native directions including PSX E extension), 28 parser
and 34 BSF. SOL DPCM D (+1 direction), lower-rate AC3/EAC3 surround D
(EAC3 44.1k 5.1 excluded), registered temporal CSCD LZO1X D, native VP9
ALTREF temporal E, DNxHD structural parser (+1). No dependency/core/patch
changes; prior MP4 clip unchanged. Linux debug/release each 648/648
R03 Rust tests, 19,575/19,575 checks (7,398 groups +12,177 separately
counted rejects); independent audit PASS in scoped checks. Full R03 OPEN.
See [Wave61 report](docs/reports/R03_PREPARATION_61.md).

### R03 mainstream and professional codec wave 62 (isolated)

296 mapped FFmpeg codec directions / 407 registered native profiles
(298 unique native directions including PSX and CSCD E extensions),
29 parser and 34 BSF. Blu-ray LPCM 16/24-bit D/E (+2 mapped directions),
DTS Core 5.1(side) LFE Mode2 D, registered native-only temporal CSCD
LZO1X E, VP8 ALTREF temporal E, WebP structural parser (+1).
No dependency/core/patch changes; prior MP4 clip unchanged. Linux
debug/release each 653/653 R03 Rust tests, 19,979/19,979 checks
(7,545 groups +12,434 separately counted rejects); independent audit
PASS in scoped checks. Full R03 OPEN.
See [Wave62 report](docs/reports/R03_PREPARATION_62.md).

### R03 mainstream and professional codec wave 63 (isolated)

298 mapped FFmpeg codec directions / 411 registered native profiles
(300 unique native directions including PSX and CSCD E extensions),
30 parser and 34 BSF. DVD LPCM 16/24-bit D/E (+2 mapped directions),
MP3 44.1kHz CBR128 with fractional padding (same-version audited
rusty_mp3 patch), Fraps compressed Huffman v2–5 D, registered
VP8 ALTREF temporal D, AMR-NB/WB framing parser (+1).
Core/prior MP4 clip unchanged. Linux debug/release each 659/659
R03 Rust tests, 20,751/20,751 checks (7,708 groups +13,043 separately
counted rejects); independent audit PASS, exact zero-fuzz MP3 patch
replay and lock chain verified. Full R03 OPEN.
See [Wave63 report](docs/reports/R03_PREPARATION_63.md).

### R03 mainstream and professional codec wave 64 (isolated)

299 mapped FFmpeg codec directions / 415 registered native profiles
(302 unique directions including PSX, CSCD and VBLE native-only E),
31 parser and 34 BSF. DVD LPCM20 D/E, exact AC3/EAC3 44.1kHz CBR384
cadence (same-version oxideav-ac3 audited patch), VBLE lossless D/E
(+1 mapped direction), HEVC RExt 12-bit 420/444 intra E (42210 excluded),
VC-2 HQ Dirac structural parser (+1). Core/prior MP4 clip unchanged.
Linux debug/release each 663/663 Rust tests, 21,171/21,171 checks
(7,834 groups +13,337 separately counted rejects); independent audit
PASS, exact prior/current Dolby patch replay and unchanged lock.
Full R03 OPEN. See [Wave64 report](docs/reports/R03_PREPARATION_64.md).

### R03 mainstream and professional codec wave 65 (isolated)

300 mapped FFmpeg codec directions / 419 native registered profiles
(303 unique directions including PSX, CSCD and VBLE native-only E),
31 parser and 36 BSF. VC-2 HQ Dirac actual D (+1 mapped direction;
one MIT crate exact admission), Blu-ray LPCM surround D/E, AAC-LC
surround D (48kHz no-PNS, same-version audited patch), HEVC RExt
42012/42210/44412 foreign IDR D, EIA608 <-> SMPTE436M BSF (+2).
Core/prior MP4 clip unchanged. Linux debug/release each 666/666
Rust tests, 22,131/22,131 checks (8,062 groups +14,069 separately
counted rejects); independent audit PASS, exact archive/lock/patch
chain verified. Full R03 OPEN. See [Wave65 report](docs/reports/R03_PREPARATION_65.md).

### R03 mainstream and professional codec wave 66 (isolated)

302 mapped FFmpeg codec directions / 427 native registered profiles
(305 unique directions including PSX, CSCD and VBLE native-only E),
32 parser and 36 BSF. Gremlin DPCM stereo D and VC-2 HQ lossless
Haar0 intra E (+2 mapped directions), AAC-LC no-PNS D 4.0/7.1 and
lower-rate surround (same-version audited patch), HEVC RExt gray10/12
and 4448 D/E, GIF parser (+1). Core/prior MP4 clip unchanged.
Linux debug/release each 671/671 Rust tests, 22,559/22,559 checks
(8,236 groups +14,323 separately counted rejects), independent audit
PASS with exact AAC prior/current patch replay. Full R03 OPEN.
See [Wave66 report](docs/reports/R03_PREPARATION_66.md).

### R03 mainstream and professional codec wave 67 (isolated)

304 mapped FFmpeg codec directions / 430 native registered profiles
(307 unique directions including PSX, CSCD and VBLE native-only E),
32 parser and 37 BSF. PCM SGA/LXF D (+2 mapped directions), AAC-LC
no-PNS surround all indexed rates and exact absent-SBR ASC, AVC
Main/High CABAC B4 reorder D, VC-2 HQ 12-bit 420/444 D/E, HAP QA
texture extraction BSF (+1). No dependency/patch/core changes;
prior MP4 clip unchanged. Linux debug/release each 678/678 Rust
tests, 23,705/23,705 checks (8,570 groups +15,135 separately counted
rejects); independent audit PASS. Full R03 OPEN.
See [Wave67 report](docs/reports/R03_PREPARATION_67.md).

### R03 mainstream and professional codec wave 68 (isolated)

306 mapped FFmpeg codec directions / 433 native registered profiles
(309 unique directions including PSX, CSCD and VBLE native-only E),
32 parser and 38 BSF. QOA D and Hap1/Hap5 D (+2 mapped directions),
AAC-LC opt-in surround PNS statistical D (controlled correlated
vector explicitly differs from FFmpeg, audited same-version patch),
AVC B4 implicit weighted D, DV25 error marker BSF (+1). Core/prior
MP4 clip unchanged. Linux debug/release each 685/685 Rust tests,
24,307/24,307 checks (8,794 groups +15,513 separately counted rejects);
independent audit PASS, exact AAC patch replay. Full R03 OPEN.
See [Wave68 report](docs/reports/R03_PREPARATION_68.md).

### R03 mainstream and professional codec wave 69 (isolated)

307 mapped FFmpeg codec directions / 436 native registered profiles
(311 unique directions including PSX, CSCD, VBLE and QOA native-only E),
33 parser and 38 BSF. Hap1/Hap5 native E (+1 mapped direction), QOA
native-only E, AAC-LC no-PNS 3.0/4.0/5.0-back E, AVC B4 explicit
weighted P + implicit weighted B D, BMP parser (+1). No dependency/
patch/core changes; prior MP4 clip unchanged. Linux debug/release
each 692/692 Rust tests, 25,041/25,041 checks (9,254 groups +15,787
separately counted rejects); independent audit PASS. Full R03 OPEN.
See [Wave69 report](docs/reports/R03_PREPARATION_69.md).

### R03 mainstream and professional codec wave 70 (isolated)

308 mapped FFmpeg codec directions / 438 native registered profiles
(312 unique directions including PSX, CSCD, VBLE and QOA native-only E),
35 parser and 38 BSF. Xan DPCM D (+1 mapped direction), AAC-LC
5.1/7.1 LFE E (audited same-version encoder patch), AVC strict reference
B-pyramid D, Hap Q/Q Alpha/Alpha-only D, ADX and G.723.1 parsers (+2).
Core/prior MP4 clip unchanged. Linux debug/release each 700/700 Rust
tests, 25,940/25,940 checks (9,554 groups +16,386 separately counted
rejects); independent audit PASS, exact AAC encoder patch replay.
Full R03 OPEN. See [Wave70 report](docs/reports/R03_PREPARATION_70.md).

### R03 mainstream and professional codec wave 71 (isolated)

309 mapped FFmpeg codec directions / 440 native registered profiles
(313 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
37 parser and 38 BSF. Westwood SND1 D (+1 mapped direction),
AAC-LC named surround E all 13 indexed clocks, AVC Main CABAC reference
B-pyramid GOP7 E, Hap Q/Q Alpha/Alpha-only E, QOI and binary PNM parsers.
Core/prior MP4 clip unchanged. Linux debug/release each 707/707 Rust
tests, 27,055/27,055 checks (10,066 grouped +16,989 expected rejects).
Independent audit PASS, exact AAC encoder patch replay. Full R03 OPEN.
See [Wave71 report](docs/reports/R03_PREPARATION_71.md).

### R03 mainstream and professional codec wave 72 (isolated)

311 mapped FFmpeg codec directions / 443 native registered profiles
(315 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
39 parser and 38 BSF. IMA MTF and QuickTime 8BPS D (+2 mapped
directions), AAC-LC statistical PNS D eight extra clocks, AVC High CABAC
reference B-pyramid E, DPX/XWD parsers (+2). Core/prior MP4 clip unchanged.
Linux debug/release each 714/714 Rust tests, 28,659/28,659 checks
(10,999 grouped +17,660 expected rejects). Independent audit PASS.
Full R03 OPEN. See [Wave72 report](docs/reports/R03_PREPARATION_72.md).

### R03 mainstream and professional codec wave 73 (isolated)

314 mapped FFmpeg codec directions / 447 native registered profiles
(318 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
39 parser and 40 BSF. PCM F16/F24 legacy float and SGIRLE D (+3
mapped directions), AC3/EAC3 3.0/quad(side) and DTS48k5.0 D,
AVC Main/High regular sliding reference B-pyramid D, noise
and skip-samples side_data BSFs (+2). Core/prior MP4 clip unchanged.
Linux debug/release each 719/719 Rust tests, 29,439/29,439 checks
(11,248 grouped +18,191 expected rejects). Independent audit PASS.
Full R03 OPEN. See [Wave73 report](docs/reports/R03_PREPARATION_73.md).

### R03 mainstream and professional codec wave 74 (isolated)

317 mapped FFmpeg codec directions / 451 native registered profiles
(321 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
41 parser and 40 BSF. RADP/XMD ADPCM and Autodesk AASC D (+3
mapped directions), x264 normal DPB4 reference B-pyramid D, EAC3
5.1(side) 32kHz 672kbit/s E with actual LFE quality improvement,
G729 and FFV1 v3 parsers (+2). Core/prior MP4 clip unchanged.
Linux debug/release each 727/727 Rust tests, 30,184/30,184 checks
(11,598 grouped +18,586 expected rejects). Independent audit PASS,
exact Dolby patch replay. Full R03 OPEN.
See [Wave74 report](docs/reports/R03_PREPARATION_74.md).

### R03 mainstream and professional codec wave 75 (isolated)

320 mapped FFmpeg codec directions / 455 native registered profiles
(324 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
41 parser and 41 BSF. MOFLEX/AGM ADPCM and truecolor FLIC/FLC D (+3
mapped directions), x264 normal DPB4 reference pyramid weighted P/B D,
AC3/EAC3 named 2.1/3.1/4.1 LFE D, dovi_split BSF (+1).
Core/prior MP4 clip unchanged. Linux debug/release each 734/734 Rust
tests, 31,536/31,536 checks (11,917 grouped +19,619 expected rejects).
Independent audit PASS. Full R03 OPEN.
See [Wave75 report](docs/reports/R03_PREPARATION_75.md).

### R03 mainstream and professional codec wave 76 (isolated)

323 mapped FFmpeg codec directions / 459 native registered profiles
(327 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
41 parser and 42 BSF. BMV and DSI CIN audio and Commodore CDXL D (+3
mapped directions), true HEVC Main10 explicitly weighted P/B temporal D,
Dolby named 3.0(back)/4.0 D, H264 redundant PPS BSF (+1).
Core/prior MP4 clip unchanged. Linux debug/release each 741/741 Rust
tests, 33,205/33,205 checks (12,118 grouped +21,087 expected rejects).
Independent audit PASS. Full R03 OPEN.
See [Wave76 report](docs/reports/R03_PREPARATION_76.md).

### R03 mainstream and professional codec wave 77 (isolated)

325 mapped FFmpeg codec directions / 463 native registered profiles
(329 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
43 parser and 42 BSF. Xbox IMA and Matrox M101 D (+2 mapped
directions), HEVC Main/Main10 weighted multireference B-pyramid D,
DTS3.0/5.1 E/D extensions, Radiance HDR and JPEG XL container parsers.
Core/prior MP4 clip unchanged. Linux debug/release each 746/746 Rust
tests, 34,251/34,251 checks (12,484 grouped +21,767 expected rejects).
Independent audit PASS. Full R03 OPEN.
See [Wave77 report](docs/reports/R03_PREPARATION_77.md).

### R03 mainstream and professional codec wave 78 (isolated)

327 mapped FFmpeg codec directions / 467 native registered profiles
(331 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
44 parser and 42 BSF. Sierra VMD audio and ATI VCR1 D (+2 mapped
directions), append-only YUV410P8 core/rawvideo, Main/Main10 weighted
GOP8 single-midpoint HEVC pyramid D, DTS24kHz quad/5.0 D/E, VC1
Advanced Profile parser. Linux debug/release each 751/751 Rust tests,
34,859/34,859 checks (12,784 grouped +22,075 rejects), independent
audit PASS. Core 238, R02 63, WAV43 and MP4 5+8 regression PASS
in both modes; independent debug same. Full R03 OPEN.
See [Wave78 report](docs/reports/R03_PREPARATION_78.md).

### R03 mainstream and professional codec wave 79 (isolated)

329 mapped FFmpeg codec directions / 470 native registered profiles
(333 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
46 parser and 42 BSF. DVD-Audio PCM and Apple QuickDraw D (+2 mapped
directions), VP9 ALTREF group8 GOP16 E, DTS24kHz 5.1 E with corrected
history-aware LFE decimation, AVS1/CAVS and AVS2 parsers.
Core/prior MP4 clip unchanged. Linux debug/release each 758/758 Rust
tests, 35,855/35,855 checks (13,381 groups +22,474 rejects).
Independent audit PASS, exact DTS patch and lock delta verified.
Full R03 OPEN. See [Wave79 report](docs/reports/R03_PREPARATION_79.md).

### R03 mainstream and professional codec wave 80 (isolated)

332 mapped FFmpeg codec directions / 474 native registered profiles
(336 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
47 parser and 43 BSF. MTAF D and native RoQ video D/E (+3 mapped
directions), adaptive VP9 ALTREF GOP16 E with real temporal filtering,
DTS48kHz5.0/5.1 E with RD quantizer scale search, TrueHD core BSF
and JPEG XS parser. Core/prior MP4 clip unchanged. Linux debug/release
each 764/764 Rust tests, 36,389/36,389 checks (13,713 groups+22,676
rejects), independent audit PASS and cumulative DTS-patch replay exact.
Full R03 OPEN. See [Wave80 report](docs/reports/R03_PREPARATION_80.md).

### R03 mainstream and professional codec wave 81 (isolated)

334 mapped FFmpeg codec directions / 481 native registered profiles
(338 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
47 parser and 44 BSF. Native SBC D/E (+2 mapped directions), temporal
RoQ D/E, HEVC RExt high-depth weighted reference B-pyramid GOP4 D,
DTS exact alternate LFE layouts, and AVC dts2pts BSF (+1).
Core/prior MP4 clip unchanged. Linux debug/release each 770/770 Rust
tests, 37,046/37,046 checks (13,905 groups +23,141 expected rejects).
Independent audit PASS, precise two MIT scalar dependencies, pristine
replay and historical lock delta verified. Full R03 OPEN.
See [Wave81 report](docs/reports/R03_PREPARATION_81.md).

### R03 mainstream and professional codec wave 82 (isolated)

336 mapped FFmpeg codec directions / 486 native registered profiles
(340 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
47 parser and 45 BSF. Native VIDC nearest-level E and Simbiosis IMAX D
(+2 mapped directions), weighted HEVC RExt GOP8 D, standard SBC 254
exact named configurations D/E, VP9 raw reorder BSF (+1).
Core/prior MP4 clip unchanged. Linux debug/release each 775/775 Rust
tests, 38,848/38,848 checks (14,762 groups +24,086 expected rejects).
Independent audit PASS, dependency lock and prior provenance unchanged.
Full R03 OPEN. See [Wave82 report](docs/reports/R03_PREPARATION_82.md).

### Native MP4 clip — Windows x64 MSVC qualification (bounded)

Actual Windows x64 runner: 62/62 Rust tests each Debug and Release,
five 20-second positive MP4 clips and 14 expected rejects; exact
independent Linux FFmpeg9.1 cross-read. All five outputs byte-identical
to verified Linux fixture outputs. No FFmpeg runtime. Unsigned CLI
preview scope only, user host and other profiles not verified.
[Windows qualification](docs/reports/MP4_CLIP_WINDOWS_QUALIFICATION_01.md).

### R03 mainstream and professional codec wave 83 (isolated)

338 mapped FFmpeg codec directions / 494 native registered profiles
(342 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
47 parser and 47 BSF. Ulead DV audio-only DIF and Deluxe Paint ANM D
(+2 mapped directions), high-depth AV1 actual hierarchical GOP16 E/D,
SBC 128 lower-bitrate named profiles and raw mSBC D only,
structured showinfo and explicit null BSFs (+2).
Core/prior Linux and Windows MP4 clip unchanged. Linux debug/release
each 782/782 Rust tests, 40,193/40,193 checks (15,289 groups +24,904
expected rejects). Independent audit PASS, dependency lock and prior
provenance unchanged. Full R03 OPEN.
See [Wave83 report](docs/reports/R03_PREPARATION_83.md).

### R03 mainstream and professional codec wave 84 (isolated)

343 mapped FFmpeg codec directions / 511 native registered profiles
(347 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
48 parser and 47 BSF. Four DSD64/128 D directions and QPEG D
(+5 mapped directions), six additional AV1 native hierarchical GOP16
paired E/D profiles, SBC 127 named 8-band middle bitrate profiles,
mSBC raw parser extension and DV audio-only DIF parser (+1 mapped row).
Core/prior Linux and Windows MP4 clip unchanged. Linux debug/release
each 787/787 Rust tests, 41,973/41,973 checks (16,134 groups +25,839
expected rejects). Independent audit PASS, dependency lock and prior
provenance unchanged. DNx probe excluded before admission.
Full R03 OPEN. See [Wave84 report](docs/reports/R03_PREPARATION_84.md).

### R03 mainstream and professional codec wave 85 (isolated)

345 mapped FFmpeg codec directions / 521 native registered profiles
(349 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
49 parser and 48 BSF. HCOM and VMware VMnc D (+2 directions), four
paired AV1 GOP32 E/D formats, 32 additional indexed DTS clock/layout
profiles, MPEG2 trace_headers BSF and canonical XBM parser.
Core/prior Linux and Windows MP4 clip unchanged. Linux debug/release
each 795/795 Rust tests, 43,419/43,419 checks (16,520 groups +26,899
expected rejects). Independent audit PASS, dependency lock and prior
provenance unchanged. Full R03 OPEN.
See [Wave85 report](docs/reports/R03_PREPARATION_85.md).

### R03 mainstream and professional codec wave 86 (isolated)

347 mapped FFmpeg codec directions / 526 native registered profiles
(351 distinct directions including PSX, CSCD, VBLE and QOA native-only E),
50 parser and 48 BSF. Smacker Huffman DPCM audio and BFI video D (+2),
three RExt HEVC weighted P-only low-delay D profiles, six alternate DTS
LFE E/D configurations and 16kHz5.1 D-only, AVC trace_headers extension
and XMA2 packet envelope parser (+1).
Core/prior Linux and Windows MP4 clip unchanged. Linux debug/release
each 801/801 Rust tests, 44,955/44,955 checks (17,083 groups +27,872
expected rejects). Independent audit PASS, dependency lock and prior
provenance unchanged. Full R03 OPEN.
See [Wave86 report](docs/reports/R03_PREPARATION_86.md).

### R03 mainstream and professional codec wave 87 (isolated)

349 mapped FFmpeg codec directions / 533 native registered profiles
(354 distinct directions including PSX, CSCD, VBLE, QOA and TSCC
native-only E), 51 parser and 48 BSF. VIMA ADPCM D and TSCC1 temporal
D/E (+2 mapped D), Main/Main10 HEVC weighted P-only low-delay D,
77 lower-bitrate named DTS configurations, HEVC trace_headers extension
and AVS3 start-code envelope parser. Core/prior Linux and Windows MP4
clip unchanged. Linux debug/release each 808/808 Rust tests,
47,643/47,643 checks (18,229 groups +29,414 expected rejects).
Independent audit PASS, dependency lock and prior provenance unchanged.
Full R03 OPEN. See [Wave87 report](docs/reports/R03_PREPARATION_87.md).

### R03 mainstream and professional codec wave 88 (isolated)

350 mapped FFmpeg codec directions / 548 native registered profiles
(355 distinct directions including PSX, CSCD, VBLE, QOA and TSCC
native-only E), 52 parser and 48 BSF. Shorten v2 whole-stream lossless D
(+1), TSCC1 RGB555/fixed palette8 temporal D/E, five further paired
AV1 GOP32 E/D formats, ten extra Dolby LFE decode profiles, AV1
trace_headers extension and IPU packet parser. Core/prior Linux and
Windows MP4 clip unchanged. Linux debug/release each 813/813 Rust tests,
48,984/48,984 checks (18,777 groups +30,207 expected rejects).
Independent audit PASS, dependency lock and prior provenance unchanged.
Full R03 OPEN. See [Wave88 report](docs/reports/R03_PREPARATION_88.md).
