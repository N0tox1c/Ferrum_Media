use crate::bitstream::reader::BitReader;
use crate::bitstream::writer::BitWriter;
use crate::crc;
use crate::error::{Error, Result};
use crate::geometry;
use crate::golomb::rice::sign_extend;
use crate::golomb::vlc::{LOG2_RUN, VlcState};
use crate::params::Parameters;
use crate::predict::{predict, predict_16s};
use crate::quant::QuantTableSet;
use crate::range::coder::{RangeDecoder, RangeEncoder};
use crate::range::symbol::CONTEXT_SIZE;

#[derive(Debug, Clone)]
pub(crate) struct SliceHeader {
    pub(crate) slice_x: u32,
    pub(crate) slice_y: u32,
    pub(crate) slice_width: u32,
    pub(crate) slice_height: u32,
    pub(crate) quant_table_set_index: Vec<u32>,
    pub(crate) picture_structure: u32,
    pub(crate) sar_num: u32,
    pub(crate) sar_den: u32,
}

impl SliceHeader {
    pub(crate) fn read(dec: &mut RangeDecoder, params: &Parameters) -> Result<Self> {
        let mut s = [128u8; CONTEXT_SIZE];
        let u = |d: &mut RangeDecoder, s: &mut [u8; CONTEXT_SIZE]| d.get_symbol(s, false) as u32;

        let slice_x = u(dec, &mut s);
        let slice_y = u(dec, &mut s);
        let slice_width = u(dec, &mut s) + 1;
        let slice_height = u(dec, &mut s) + 1;

        let index_count = geometry::quant_table_set_index_count(
            params.chroma_planes,
            params.extra_plane,
            params.version,
        );
        let mut quant_table_set_index = Vec::with_capacity(index_count);
        for _ in 0..index_count {
            let idx = u(dec, &mut s);
            if idx as usize >= params.quant_table_sets.len() {
                return Err(Error::InvalidBitstream(
                    "quant_table_set_index out of range",
                ));
            }
            quant_table_set_index.push(idx);
        }

        let picture_structure = u(dec, &mut s);
        let sar_num = u(dec, &mut s);
        let sar_den = u(dec, &mut s);

        if params.version >= 4 {
            #[cfg(feature = "v4")]
            {
                let _reset_contexts = dec.get_rac(&mut s[0]);
                let _slice_coding_mode = u(dec, &mut s);
                let _remap_mode = u(dec, &mut s);
            }
            #[cfg(not(feature = "v4"))]
            return Err(Error::Unsupported(
                "FFV1 version 4 (enable the `v4` feature)",
            ));
        }

        Ok(SliceHeader {
            slice_x,
            slice_y,
            slice_width,
            slice_height,
            quant_table_set_index,
            picture_structure,
            sar_num,
            sar_den,
        })
    }

    pub(crate) fn whole_frame(params: &Parameters) -> Self {
        let index_count = geometry::quant_table_set_index_count(
            params.chroma_planes,
            params.extra_plane,
            params.version,
        );
        SliceHeader {
            slice_x: 0,
            slice_y: 0,
            slice_width: params.num_h_slices,
            slice_height: params.num_v_slices,
            quant_table_set_index: vec![0; index_count],
            picture_structure: 0,
            sar_num: 0,
            sar_den: 0,
        }
    }

    pub(crate) fn write(&self, enc: &mut RangeEncoder, params: &Parameters) {
        let mut s = [128u8; CONTEXT_SIZE];
        let u = |e: &mut RangeEncoder, s: &mut [u8; CONTEXT_SIZE], v: u32| {
            e.put_symbol(s, v as i32, false)
        };

        u(enc, &mut s, self.slice_x);
        u(enc, &mut s, self.slice_y);
        u(enc, &mut s, self.slice_width - 1);
        u(enc, &mut s, self.slice_height - 1);
        for &idx in &self.quant_table_set_index {
            u(enc, &mut s, idx);
        }
        u(enc, &mut s, self.picture_structure);
        u(enc, &mut s, self.sar_num);
        u(enc, &mut s, self.sar_den);

        if params.version >= 4 {
            #[cfg(feature = "v4")]
            {
                enc.put_rac(&mut s[0], false);
                u(enc, &mut s, 0);
                u(enc, &mut s, 0);
            }
        }
    }
}

pub(crate) fn footer_size(ec: u32) -> usize {
    if ec != 0 { 3 + 1 + 4 } else { 3 }
}

pub(crate) fn read_slice_size(footer: &[u8]) -> u32 {
    (u32::from(footer[0]) << 16) | (u32::from(footer[1]) << 8) | u32::from(footer[2])
}

#[inline]
fn fetch(buf: &[i32], pw: usize, x: i32, y: i32) -> i32 {
    if y < 0 {
        return 0;
    }
    let yu = y as usize;
    if x < 0 {
        if x == -2 {
            return 0;
        }
        if yu == 0 {
            return 0;
        }
        return buf[(yu - 1) * pw];
    }
    let xu = x as usize;
    if xu >= pw {
        return buf[yu * pw + (pw - 1)];
    }
    buf[yu * pw + xu]
}

#[inline]
fn neighbors_and_context(
    buf: &[i32],
    pw: usize,
    qset: &QuantTableSet,
    x: i32,
    y: i32,
) -> (i32, i32, i32, usize, bool) {
    let l = fetch(buf, pw, x - 1, y);
    let t = fetch(buf, pw, x, y - 1);
    let tl = fetch(buf, pw, x - 1, y - 1);
    let tr = fetch(buf, pw, x + 1, y - 1);
    let left2 = fetch(buf, pw, x - 2, y);
    let top2 = fetch(buf, pw, x, y - 2);
    let (ctx, flip) = qset.context(l, t, tr, tl, left2, top2);
    (l, t, tl, ctx, flip)
}

#[inline]
fn reconstruct(
    pred_inputs: (i32, i32, i32),
    diff: i32,
    flip: bool,
    mask: i32,
    use_16s: bool,
) -> i32 {
    let (l, t, tl) = pred_inputs;
    let diff = if flip { diff.wrapping_neg() } else { diff };
    let pred = if use_16s {
        predict_16s(l, t, tl)
    } else {
        predict(l, t, tl)
    };
    pred.wrapping_add(diff) & mask
}

#[inline]
fn sample_mask(bits: u32) -> i32 {
    if bits >= 32 { -1 } else { (1i32 << bits) - 1 }
}

#[allow(clippy::too_many_arguments)]
fn decode_line_range(
    dec: &mut RangeDecoder,
    qset: &QuantTableSet,
    states: &mut [[u8; CONTEXT_SIZE]],
    buf: &mut [i32],
    pw: usize,
    y: i32,
    bits: u32,
    use_16s: bool,
) {
    let mask = sample_mask(bits);
    for x in 0..pw as i32 {
        let (l, t, tl, ctx, flip) = neighbors_and_context(buf, pw, qset, x, y);
        let diff = dec.get_symbol(&mut states[ctx], true);
        buf[(y as usize) * pw + (x as usize)] = reconstruct((l, t, tl), diff, flip, mask, use_16s);
    }
}

#[allow(clippy::too_many_arguments)]
fn decode_line_golomb(
    r: &mut BitReader,
    qset: &QuantTableSet,
    states: &mut [VlcState],
    buf: &mut [i32],
    pw: usize,
    y: i32,
    run_index: &mut usize,
    bits: u32,
) {
    let mask = sample_mask(bits);
    let mut run_count: i32 = 0;
    let mut run_mode: u8 = 0;

    for x in 0..pw as i32 {
        let (l, t, tl, ctx, flip) = neighbors_and_context(buf, pw, qset, x, y);

        if ctx == 0 && run_mode == 0 {
            run_mode = 1;
        }

        let diff = if run_mode != 0 {
            if run_count == 0 && run_mode == 1 {
                if r.get_bits(1) != 0 {
                    run_count = 1 << LOG2_RUN[*run_index];
                    if (x as usize) + (run_count as usize) <= pw && *run_index + 1 < LOG2_RUN.len()
                    {
                        *run_index += 1;
                    }
                } else {
                    let bits_in_run = LOG2_RUN[*run_index];
                    run_count = if bits_in_run != 0 {
                        r.get_bits(u32::from(bits_in_run)) as i32
                    } else {
                        0
                    };
                    if *run_index > 0 {
                        *run_index -= 1;
                    }
                    run_mode = 2;
                }
            }
            run_count -= 1;
            if run_count < 0 {
                run_mode = 0;
                run_count = 0;
                let mut d = states[ctx].get_symbol(r, bits);
                if d >= 0 {
                    d += 1;
                }
                d
            } else {
                0
            }
        } else {
            states[ctx].get_symbol(r, bits)
        };

        buf[(y as usize) * pw + (x as usize)] =
            reconstruct((l, t, tl), diff, flip, mask, use_16s_for_golomb());
    }
}

#[inline]
fn use_16s_for_golomb() -> bool {
    false
}

#[allow(clippy::too_many_arguments)]
fn encode_line_range(
    enc: &mut RangeEncoder,
    qset: &QuantTableSet,
    states: &mut [[u8; CONTEXT_SIZE]],
    buf: &[i32],
    pw: usize,
    y: i32,
    bits: u32,
    use_16s: bool,
) {
    for x in 0..pw as i32 {
        let (l, t, tl, ctx, flip) = neighbors_and_context(buf, pw, qset, x, y);
        let sample = buf[(y as usize) * pw + (x as usize)];
        let pred = if use_16s {
            predict_16s(l, t, tl)
        } else {
            predict(l, t, tl)
        };
        let target = sign_extend(sample - pred, bits);
        let stored = if flip { -target } else { target };
        enc.put_symbol(&mut states[ctx], stored, true);
    }
}

#[inline]
fn flush_full_run(w: &mut BitWriter, run_count: &mut i32, run_index: &mut usize) {
    while *run_count >= (1 << LOG2_RUN[*run_index]) {
        *run_count -= 1 << LOG2_RUN[*run_index];
        if *run_index + 1 < LOG2_RUN.len() {
            *run_index += 1;
        }
        w.put_bit(1);
    }
}

#[allow(clippy::too_many_arguments)]
fn encode_line_golomb(
    w: &mut BitWriter,
    qset: &QuantTableSet,
    states: &mut [VlcState],
    buf: &[i32],
    pw: usize,
    y: i32,
    run_index: &mut usize,
    bits: u32,
) {
    let mut run_count: i32 = 0;
    let mut run_mode: u8 = 0;

    for x in 0..pw as i32 {
        let (l, t, tl, ctx, flip) = neighbors_and_context(buf, pw, qset, x, y);
        let sample = buf[(y as usize) * pw + (x as usize)];
        let pred = predict(l, t, tl);
        let target = sign_extend(sample - pred, bits);
        let diff = if flip { -target } else { target };

        if ctx == 0 {
            run_mode = 1;
        }

        if run_mode != 0 {
            if diff != 0 {
                flush_full_run(w, &mut run_count, run_index);
                w.put_bits(run_count as u32, 1 + u32::from(LOG2_RUN[*run_index]));
                if *run_index > 0 {
                    *run_index -= 1;
                }
                run_count = 0;
                run_mode = 0;
                let coded = if diff > 0 { diff - 1 } else { diff };
                states[ctx].put_symbol(w, coded, bits);
            } else {
                run_count += 1;
            }
        } else {
            states[ctx].put_symbol(w, diff, bits);
        }
    }

    if run_mode != 0 {
        flush_full_run(w, &mut run_count, run_index);
        if run_count > 0 {
            w.put_bit(1);
        }
    }
}

pub(crate) struct PlaneLayout {
    group: usize,
    set_idx: usize,
    pub(crate) pw: usize,
    pub(crate) ph: usize,
    pub(crate) offset_x: u32,
    pub(crate) offset_y: u32,
}

pub(crate) fn plane_layouts(
    params: &Parameters,
    header: &SliceHeader,
    frame_width: u32,
    frame_height: u32,
) -> Vec<PlaneLayout> {
    let (slice_px, slice_pw) = geometry::slice_pixel_horizontal(
        header.slice_x,
        header.slice_width,
        frame_width,
        params.num_h_slices,
    );
    let (slice_py, slice_ph) = geometry::slice_pixel_vertical(
        header.slice_y,
        header.slice_height,
        frame_height,
        params.num_v_slices,
    );

    (0..params.primary_color_count())
        .map(|p| {
            let group = geometry::quant_table_set_index_for_plane(
                p,
                params.version,
                params.chroma_planes,
                params.extra_plane,
            );
            let set_idx = header.quant_table_set_index[group] as usize;
            let pw = geometry::plane_pixel_width(
                slice_pw,
                p,
                params.chroma_planes,
                params.log2_h_chroma_subsample,
            );
            let ph = geometry::plane_pixel_height(
                slice_ph,
                p,
                params.chroma_planes,
                params.log2_v_chroma_subsample,
            );
            let (offset_x, offset_y) = if params.chroma_planes && (p == 1 || p == 2) {
                (
                    slice_px >> params.log2_h_chroma_subsample,
                    slice_py >> params.log2_v_chroma_subsample,
                )
            } else {
                (slice_px, slice_py)
            };
            PlaneLayout {
                group,
                set_idx,
                pw: pw as usize,
                ph: ph as usize,
                offset_x,
                offset_y,
            }
        })
        .collect()
}

pub(crate) struct SlicePlane {
    pub(crate) offset_x: u32,
    pub(crate) offset_y: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) samples: Vec<i32>,
}

fn plane_diff_bits(params: &Parameters, _plane: usize) -> u32 {
    if params.colorspace_type == 1 {
        params.bits_per_raw_sample + 1
    } else {
        params.bits_per_raw_sample
    }
}

fn finish_planes(
    params: &Parameters,
    layouts: &[PlaneLayout],
    mut buffers: Vec<Vec<i32>>,
) -> Vec<SlicePlane> {
    if params.colorspace_type == 1 {
        let variant =
            crate::colorspace::RctVariant::select(params.bits_per_raw_sample, params.extra_plane);
        let bps = params.bits_per_raw_sample;
        let (head, tail) = buffers.split_at_mut(1);
        let (cb_buf, cr_buf) = tail.split_at_mut(1);
        for ((y, cb), cr) in head[0]
            .iter_mut()
            .zip(cb_buf[0].iter_mut())
            .zip(cr_buf[0].iter_mut())
        {
            let (r, g, b) = crate::colorspace::rct_inverse(*y, *cb, *cr, bps, variant);
            *y = g;
            *cb = b;
            *cr = r;
        }
    }

    layouts
        .iter()
        .zip(buffers)
        .map(|(layout, samples)| SlicePlane {
            offset_x: layout.offset_x,
            offset_y: layout.offset_y,
            width: layout.pw as u32,
            height: layout.ph as u32,
            samples,
        })
        .collect()
}

trait PlaneLineCoder {
    #[allow(clippy::too_many_arguments)]
    fn code_line(
        &mut self,
        group: usize,
        qset: &QuantTableSet,
        buf: &mut [i32],
        pw: usize,
        y: i32,
        run_index: &mut usize,
        bits: u32,
        use_16s: bool,
    );
}

fn traverse_planes<C: PlaneLineCoder>(
    coder: &mut C,
    params: &Parameters,
    layouts: &[PlaneLayout],
    buffers: &mut [Vec<i32>],
) {
    let use_16s = params.colorspace_type == 0 && params.bits_per_raw_sample == 16;
    if params.colorspace_type == 0 {
        for (pi, layout) in layouts.iter().enumerate() {
            let qset = &params.quant_table_sets[layout.set_idx];
            let bits = plane_diff_bits(params, pi);
            let mut run_index = 0usize;
            for y in 0..layout.ph as i32 {
                coder.code_line(
                    layout.group,
                    qset,
                    &mut buffers[pi],
                    layout.pw,
                    y,
                    &mut run_index,
                    bits,
                    use_16s,
                );
            }
        }
    } else {
        let ph = layouts[0].ph;
        let mut run_index = 0usize;
        for y in 0..ph as i32 {
            for (pi, layout) in layouts.iter().enumerate() {
                let qset = &params.quant_table_sets[layout.set_idx];
                let bits = plane_diff_bits(params, pi);
                coder.code_line(
                    layout.group,
                    qset,
                    &mut buffers[pi],
                    layout.pw,
                    y,
                    &mut run_index,
                    bits,
                    use_16s,
                );
            }
        }
    }
}

struct RangeDecodeCoder<'a, 'd> {
    dec: &'a mut RangeDecoder<'d>,
    states: Vec<Vec<[u8; CONTEXT_SIZE]>>,
}
impl PlaneLineCoder for RangeDecodeCoder<'_, '_> {
    fn code_line(
        &mut self,
        group: usize,
        qset: &QuantTableSet,
        buf: &mut [i32],
        pw: usize,
        y: i32,
        _run_index: &mut usize,
        bits: u32,
        use_16s: bool,
    ) {
        decode_line_range(
            self.dec,
            qset,
            &mut self.states[group],
            buf,
            pw,
            y,
            bits,
            use_16s,
        );
    }
}

struct RangeEncodeCoder<'a> {
    enc: &'a mut RangeEncoder,
    states: Vec<Vec<[u8; CONTEXT_SIZE]>>,
}
impl PlaneLineCoder for RangeEncodeCoder<'_> {
    fn code_line(
        &mut self,
        group: usize,
        qset: &QuantTableSet,
        buf: &mut [i32],
        pw: usize,
        y: i32,
        _run_index: &mut usize,
        bits: u32,
        use_16s: bool,
    ) {
        encode_line_range(
            self.enc,
            qset,
            &mut self.states[group],
            buf,
            pw,
            y,
            bits,
            use_16s,
        );
    }
}

struct GolombDecodeCoder<'a, 'd> {
    r: &'a mut BitReader<'d>,
    states: Vec<Vec<VlcState>>,
}
impl PlaneLineCoder for GolombDecodeCoder<'_, '_> {
    fn code_line(
        &mut self,
        group: usize,
        qset: &QuantTableSet,
        buf: &mut [i32],
        pw: usize,
        y: i32,
        run_index: &mut usize,
        bits: u32,
        _use_16s: bool,
    ) {
        decode_line_golomb(
            self.r,
            qset,
            &mut self.states[group],
            buf,
            pw,
            y,
            run_index,
            bits,
        );
    }
}

struct GolombEncodeCoder<'a> {
    w: &'a mut BitWriter,
    states: Vec<Vec<VlcState>>,
}
impl PlaneLineCoder for GolombEncodeCoder<'_> {
    fn code_line(
        &mut self,
        group: usize,
        qset: &QuantTableSet,
        buf: &mut [i32],
        pw: usize,
        y: i32,
        run_index: &mut usize,
        bits: u32,
        _use_16s: bool,
    ) {
        encode_line_golomb(
            self.w,
            qset,
            &mut self.states[group],
            buf,
            pw,
            y,
            run_index,
            bits,
        );
    }
}

fn golomb_state_arrays(params: &Parameters, header: &SliceHeader) -> Vec<Vec<VlcState>> {
    header
        .quant_table_set_index
        .iter()
        .map(|&set_idx| {
            let cc = params.quant_table_sets[set_idx as usize].context_count();
            vec![VlcState::default(); cc]
        })
        .collect()
}

pub(crate) fn decode_content_range(
    dec: &mut RangeDecoder,
    params: &Parameters,
    header: &SliceHeader,
    frame_width: u32,
    frame_height: u32,
) -> Result<Vec<SlicePlane>> {
    let layouts = plane_layouts(params, header, frame_width, frame_height);
    let mut buffers: Vec<Vec<i32>> = layouts.iter().map(|l| vec![0i32; l.pw * l.ph]).collect();
    let mut coder = RangeDecodeCoder {
        dec,
        states: group_state_arrays(params, header),
    };
    traverse_planes(&mut coder, params, &layouts, &mut buffers);
    Ok(finish_planes(params, &layouts, buffers))
}

pub(crate) fn decode_content_golomb(
    r: &mut BitReader,
    params: &Parameters,
    header: &SliceHeader,
    frame_width: u32,
    frame_height: u32,
) -> Result<Vec<SlicePlane>> {
    let layouts = plane_layouts(params, header, frame_width, frame_height);
    let mut buffers: Vec<Vec<i32>> = layouts.iter().map(|l| vec![0i32; l.pw * l.ph]).collect();
    let mut coder = GolombDecodeCoder {
        r,
        states: golomb_state_arrays(params, header),
    };
    traverse_planes(&mut coder, params, &layouts, &mut buffers);
    Ok(finish_planes(params, &layouts, buffers))
}

fn start_planes(params: &Parameters, buffers: &mut [Vec<i32>]) {
    if params.colorspace_type != 1 {
        return;
    }
    let variant =
        crate::colorspace::RctVariant::select(params.bits_per_raw_sample, params.extra_plane);
    let bps = params.bits_per_raw_sample;
    let (head, tail) = buffers.split_at_mut(1);
    let (b_buf, r_buf) = tail.split_at_mut(1);
    for ((g, b), r) in head[0]
        .iter_mut()
        .zip(b_buf[0].iter_mut())
        .zip(r_buf[0].iter_mut())
    {
        let (y, cb, cr) = crate::colorspace::rct_forward(*r, *g, *b, bps, variant);
        *g = y;
        *b = cb;
        *r = cr;
    }
}

pub(crate) fn encode_content_range(
    enc: &mut RangeEncoder,
    params: &Parameters,
    header: &SliceHeader,
    frame_width: u32,
    frame_height: u32,
    mut buffers: Vec<Vec<i32>>,
) {
    let layouts = plane_layouts(params, header, frame_width, frame_height);
    start_planes(params, &mut buffers);
    let mut coder = RangeEncodeCoder {
        enc,
        states: group_state_arrays(params, header),
    };
    traverse_planes(&mut coder, params, &layouts, &mut buffers);
}

pub(crate) fn encode_content_golomb(
    w: &mut BitWriter,
    params: &Parameters,
    header: &SliceHeader,
    frame_width: u32,
    frame_height: u32,
    mut buffers: Vec<Vec<i32>>,
) {
    let layouts = plane_layouts(params, header, frame_width, frame_height);
    start_planes(params, &mut buffers);
    let mut coder = GolombEncodeCoder {
        w,
        states: golomb_state_arrays(params, header),
    };
    traverse_planes(&mut coder, params, &layouts, &mut buffers);
}

fn group_state_arrays(params: &Parameters, header: &SliceHeader) -> Vec<Vec<[u8; CONTEXT_SIZE]>> {
    header
        .quant_table_set_index
        .iter()
        .map(|&set_idx| {
            let set_idx = set_idx as usize;
            let cc = params.quant_table_sets[set_idx].context_count();
            (0..cc).map(|c| params.initial_state(set_idx, c)).collect()
        })
        .collect()
}

pub(crate) fn verify_slice_crc(slice_bytes: &[u8], ec: u32, version: u32) -> Result<()> {
    if ec == 0 {
        return Ok(());
    }
    let crcref = crate::config::crcref_for_ec(ec, version);
    if crc::verify(slice_bytes, crcref) {
        Ok(())
    } else {
        Err(Error::CrcMismatch)
    }
}

pub(crate) fn read_footer_fields(slice_bytes: &[u8], ec: u32) -> Result<()> {
    let fs = footer_size(ec);
    if slice_bytes.len() < fs {
        return Err(Error::Truncated);
    }
    let mut r = BitReader::new(&slice_bytes[slice_bytes.len() - fs..]);
    let _slice_size = r.try_get_bits(24)?;
    if ec != 0 {
        let _error_status = r.try_get_bits(8)?;
        let _crc = r.try_get_bits(32)?;
    }
    Ok(())
}
