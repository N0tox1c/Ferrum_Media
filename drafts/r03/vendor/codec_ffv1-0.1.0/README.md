# codec_ffv1

Container-agnostic implementation of the [FFV1](https://datatracker.ietf.org/doc/html/rfc9043)
lossless video codec in safe Rust

- **Stable bitstream versions 0, 1, and 3** implemented.
- **Version 4** (experimental) is gated behind the `v4` Cargo feature.

## Usage

```rust
use codec_ffv1::{Decoder, Encoder, Frame, Plane};

// Version 3+: configure from the container-supplied Configuration Record.
let encoder = Encoder::from_configuration_record(&config_record)?;
let packet = encoder.encode_frame(&frame, /* keyframe */ true, width, height)?;
let config_record = encoder.configuration_record().unwrap();

let mut decoder = Decoder::from_configuration_record(&config_record)?;
let decoded = decoder.decode_frame(&packet, width, height)?;
# Ok::<(), codec_ffv1::Error>(())
```

See [`examples/roundtrip.rs`](examples/roundtrip.rs) for a runnable end-to-end
example (`cargo run --example roundtrip`).

### Versions 0/1 (parameters in the keyframe)

```rust
use codec_ffv1::Decoder;

let mut decoder = Decoder::new();            // no Configuration Record
let frame = decoder.decode_frame(&packet, width, height)?;
assert!(decoder.parameters().is_some());     // learned from the keyframe
# Ok::<(), codec_ffv1::Error>(())
```

## Testing

```sh
cargo test                     # stable v0/v1/v3
cargo test --features v4       # + experimental version 4
cargo clippy --all-targets
```
