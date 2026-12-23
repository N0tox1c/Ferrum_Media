use crate::error::{Error, Result};
pub(crate) const MAX_LUMA_PIXELS: u64 = 1 << 28;
pub(crate) fn check_dimensions(width: u32, height: u32) -> Result<()> {
    if width == 0 || height == 0 {
        return Err(Error::InvalidArgument("frame dimensions must be non-zero"));
    }
    if u64::from(width) * u64::from(height) > MAX_LUMA_PIXELS {
        return Err(Error::Unsupported(
            "frame dimensions exceed the supported maximum",
        ));
    }
    Ok(())
}

pub(crate) fn primary_color_count(chroma_planes: bool, extra_plane: bool) -> usize {
    1 + if chroma_planes { 2 } else { 0 } + usize::from(extra_plane)
}

pub(crate) fn quant_table_set_index_count(
    chroma_planes: bool,
    extra_plane: bool,
    version: u32,
) -> usize {
    1 + usize::from(chroma_planes || version <= 3) + usize::from(extra_plane)
}

pub(crate) fn quant_table_set_index_for_plane(
    plane: usize,
    version: u32,
    chroma_planes: bool,
    extra_plane: bool,
) -> usize {
    let extra_index = primary_color_count(chroma_planes, extra_plane) - 1;
    if extra_plane && plane == extra_index {
        if version <= 3 || chroma_planes { 2 } else { 1 }
    } else if plane == 0 {
        0
    } else {
        1
    }
}

#[inline]
fn slice_pixel_pos(index: u32, frame_size: u32, num_slices: u32) -> u32 {
    ((u64::from(index) * u64::from(frame_size)) / u64::from(num_slices)) as u32
}

pub(crate) fn slice_pixel_horizontal(
    slice_x: u32,
    slice_width: u32,
    frame_width: u32,
    num_h_slices: u32,
) -> (u32, u32) {
    let x = slice_pixel_pos(slice_x, frame_width, num_h_slices);
    let x_end = slice_pixel_pos(slice_x + slice_width, frame_width, num_h_slices);
    (x, x_end - x)
}

pub(crate) fn slice_pixel_vertical(
    slice_y: u32,
    slice_height: u32,
    frame_height: u32,
    num_v_slices: u32,
) -> (u32, u32) {
    let y = slice_pixel_pos(slice_y, frame_height, num_v_slices);
    let y_end = slice_pixel_pos(slice_y + slice_height, frame_height, num_v_slices);
    (y, y_end - y)
}

pub(crate) fn plane_pixel_width(
    slice_pixel_width: u32,
    plane: usize,
    chroma_planes: bool,
    log2_h_chroma_subsample: u32,
) -> u32 {
    if chroma_planes && (plane == 1 || plane == 2) {
        ceil_shift(slice_pixel_width, log2_h_chroma_subsample)
    } else {
        slice_pixel_width
    }
}

pub(crate) fn plane_pixel_height(
    slice_pixel_height: u32,
    plane: usize,
    chroma_planes: bool,
    log2_v_chroma_subsample: u32,
) -> u32 {
    if chroma_planes && (plane == 1 || plane == 2) {
        ceil_shift(slice_pixel_height, log2_v_chroma_subsample)
    } else {
        slice_pixel_height
    }
}

#[inline]
fn ceil_shift(value: u32, shift: u32) -> u32 {
    let add = (1u32 << shift) - 1;
    (value + add) >> shift
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_color_counts() {
        assert_eq!(primary_color_count(false, false), 1);
        assert_eq!(primary_color_count(false, true), 2);
        assert_eq!(primary_color_count(true, false), 3);
        assert_eq!(primary_color_count(true, true), 4);
    }

    #[test]
    fn quant_index_counts_and_selection() {
        assert_eq!(quant_table_set_index_count(false, false, 3), 2);
        assert_eq!(quant_table_set_index_count(true, true, 3), 3);
        assert_eq!(quant_table_set_index_count(false, false, 4), 1);
        assert_eq!(quant_table_set_index_count(false, true, 4), 2);

        assert_eq!(quant_table_set_index_for_plane(0, 3, true, true), 0);
        assert_eq!(quant_table_set_index_for_plane(1, 3, true, true), 1);
        assert_eq!(quant_table_set_index_for_plane(2, 3, true, true), 1);
        assert_eq!(quant_table_set_index_for_plane(3, 3, true, true), 2);
        assert_eq!(quant_table_set_index_for_plane(1, 4, false, true), 1);
        assert_eq!(quant_table_set_index_for_plane(3, 4, true, true), 2);
    }

    #[test]
    fn slice_geometry_tiles_the_frame() {
        let (fw, fh, nh, nv) = (64u32, 48u32, 2u32, 2u32);
        let mut covered = vec![vec![0u8; fw as usize]; fh as usize];
        for sy in 0..nv {
            for sx in 0..nh {
                let (px, w) = slice_pixel_horizontal(sx, 1, fw, nh);
                let (py, h) = slice_pixel_vertical(sy, 1, fh, nv);
                assert_eq!((w, h), (32, 24));
                for y in py..py + h {
                    for x in px..px + w {
                        covered[y as usize][x as usize] += 1;
                    }
                }
            }
        }
        for row in &covered {
            assert!(row.iter().all(|&c| c == 1));
        }
    }

    #[test]
    fn slice_geometry_uneven_division() {
        let (x0, w0) = slice_pixel_horizontal(0, 1, 65, 2);
        let (x1, w1) = slice_pixel_horizontal(1, 1, 65, 2);
        assert_eq!((x0, w0), (0, 32));
        assert_eq!((x1, w1), (32, 33));
    }

    #[test]
    fn plane_dimensions_under_subsampling() {
        assert_eq!(plane_pixel_width(33, 1, true, 1), 17);
        assert_eq!(plane_pixel_height(25, 2, true, 1), 13);
        assert_eq!(plane_pixel_width(33, 0, true, 1), 33);
        assert_eq!(plane_pixel_width(33, 1, true, 0), 33);
    }
}
