#[inline]
pub(crate) fn median(a: i32, b: i32, c: i32) -> i32 {
    a + b + c - a.min(b).min(c) - a.max(b).max(c)
}

#[inline]
pub(crate) fn predict(l: i32, t: i32, tl: i32) -> i32 {
    median(l, t, l + t - tl)
}

#[inline]
fn as_i16(x: i32) -> i32 {
    if x >= 32768 { x - 65536 } else { x }
}

#[inline]
pub(crate) fn predict_16s(l: i32, t: i32, tl: i32) -> i32 {
    let l = as_i16(l);
    let t = as_i16(t);
    let tl = as_i16(tl);
    median(l, t, l + t - tl)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_picks_middle() {
        assert_eq!(median(1, 2, 3), 2);
        assert_eq!(median(3, 1, 2), 2);
        assert_eq!(median(2, 2, 2), 2);
        assert_eq!(median(-5, 0, 5), 0);
        assert_eq!(median(10, 10, -3), 10);
    }

    #[test]
    fn predict_matches_jpeg_ls_template() {
        assert_eq!(predict(10, 12, 11), 11);
        assert_eq!(predict(10, 20, 0), 20);
        assert_eq!(predict(10, 20, 40), 10);
    }

    #[test]
    fn predict_16s_reinterprets_high_values_as_negative() {
        assert_eq!(predict_16s(65535, 65535, 65535), -1);
        assert_eq!(predict_16s(32768, 0, 0), predict(-32768, 0, 0));
        assert_eq!(predict_16s(100, 200, 150), predict(100, 200, 150));
    }
}
