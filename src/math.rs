//! The arithmetic [`crate::kanaformer`] runs on: 8-bit matrices with a scale per row,
//! widened to `f32` a row at a time, and the products, sums and exponentials it needs,
//! with AVX2 where the CPU has it.

pub(crate) struct Matrix {
    pub(crate) cols: usize,
    pub(crate) scale: Vec<f32>,
    pub(crate) data: Vec<i8>,
}

impl Matrix {
    pub(crate) fn row(&self, r: usize) -> &[i8] {
        &self.data[r * self.cols..(r + 1) * self.cols]
    }

    /// `x` holds vectors of length `cols`, one after another. Large products are split by
    /// rows across a few threads.
    pub(crate) fn apply(&self, x: &[f32], bias: &[f32]) -> Vec<f32> {
        let rows = self.scale.len();
        let count = x.len() / self.cols;
        let mut out = vec![0.0; count * rows];
        let threads = threads_for(rows * count * self.cols).min(rows);
        if threads <= 1 {
            self.apply_rows(x, bias, 0..rows, &mut out, rows);
            return out;
        }
        let band = rows.div_ceil(threads);
        let parts: Vec<Vec<f32>> = std::thread::scope(|scope| {
            let running: Vec<_> = (0..rows)
                .step_by(band)
                .map(|start| {
                    let end = (start + band).min(rows);
                    scope.spawn(move || {
                        let mut part = vec![0.0; count * (end - start)];
                        self.apply_rows(x, bias, start..end, &mut part, end - start);
                        part
                    })
                })
                .collect();
            running
                .into_iter()
                .map(|t| t.join().expect("a product thread panicked"))
                .collect()
        });
        for (k, part) in parts.iter().enumerate() {
            let width = part.len() / count.max(1);
            for v in 0..count {
                out[v * rows + k * band..][..width].copy_from_slice(&part[v * width..][..width]);
            }
        }
        out
    }

    /// The rows `range` of the product, into `out` as `count` vectors `stride` apart.
    fn apply_rows(
        &self,
        x: &[f32],
        bias: &[f32],
        range: std::ops::Range<usize>,
        out: &mut [f32],
        stride: usize,
    ) {
        let cols = self.cols;
        let count = x.len() / cols;
        if count < FEW {
            for (i, r) in range.enumerate() {
                let bias = bias.get(r).copied().unwrap_or(0.0);
                for (v, vector) in x.chunks_exact(cols).enumerate() {
                    out[v * stride + i] = dot_i8(self.row(r), vector) * self.scale[r] + bias;
                }
            }
            return;
        }
        let mut wide = vec![0.0f32; cols];
        let eights = x.chunks_exact(8 * cols);
        // The vectors left over, filled up with zeros to eight: one product of eight is
        // cheaper than a few single ones.
        let mut rest = eights.remainder().to_vec();
        rest.resize(if rest.is_empty() { 0 } else { 8 * cols }, 0.0);
        for (i, r) in range.enumerate() {
            widen(self.row(r), self.scale[r], &mut wide);
            let bias = bias.get(r).copied().unwrap_or(0.0);
            let mut outs = out.iter_mut().skip(i).step_by(stride);
            for eight in eights.clone().chain(rest.chunks_exact(8 * cols)) {
                // The products go first in the zip: the other way round it would take
                // a ninth place from `outs` before noticing there are only eight
                for (d, o) in dot8(&wide, eight).into_iter().zip(&mut outs) {
                    *o = d + bias;
                }
            }
        }
    }
}

/// Below this many vectors a row is multiplied as it is, not widened first.
const FEW: usize = 4;
/// Multiply-adds per thread worth starting it for.
const WORK_PER_THREAD: usize = 1 << 21;
/// At most this many threads share one product: an input method shouldn't take the
/// whole CPU, and the product is no faster for many more.
const MAX_THREADS: usize = 4;

fn threads_for(work: usize) -> usize {
    static CPUS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let cpus = *CPUS.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
    (work / WORK_PER_THREAD).clamp(1, cpus.min(MAX_THREADS))
}

pub(crate) struct Reader<'a>(pub(crate) &'a [u8]);

impl<'a> Reader<'a> {
    pub(crate) fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    pub(crate) fn u32(&mut self) -> Option<usize> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as usize)
    }

    pub(crate) fn f32s(&mut self, n: usize) -> Option<Vec<f32>> {
        let bytes = self.take(n.checked_mul(4)?)?;
        Some(
            bytes
                .as_chunks()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect(),
        )
    }

    pub(crate) fn matrix(&mut self, rows: usize, cols: usize) -> Option<Matrix> {
        let scale = self.f32s(rows)?;
        let data = self.take(rows.checked_mul(cols)?)?;
        Some(Matrix {
            cols,
            scale,
            data: data.iter().map(|&b| b as i8).collect(),
        })
    }
}

pub(crate) fn softmax(v: &mut [f32]) {
    let total = log_sum_exp(v);
    v.iter_mut().for_each(|x| *x = exp(*x - total));
}

/// e^x to about six digits, in plain arithmetic that the compiler can do eight at a
/// time. Scoring one conversion takes about a million of these.
#[inline(always)]
pub(crate) fn exp(x: f32) -> f32 {
    /// Adding this rounds to a whole number, left in the low bits of the sum.
    const ROUND: f32 = 12_582_912.0;
    let x = x.clamp(-87.0, 88.0);
    let shifted = x * std::f32::consts::LOG2_E + ROUND;
    let r = x - (shifted - ROUND) * std::f32::consts::LN_2;
    let series = 1.0
        + r * (1.0
            + r * (0.5 + r * (1.0 / 6.0 + r * (1.0 / 24.0 + r * (1.0 / 120.0 + r / 720.0)))));
    series * f32::from_bits(shifted.to_bits().wrapping_add(127) << 23)
}

#[inline(always)]
fn log_sum_exp_plain(v: &[f32]) -> f32 {
    let top = v.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sums = [0.0f32; 16];
    let (parts, tail) = v.as_chunks::<16>();
    let tail: f32 = tail.iter().map(|x| exp(x - top)).sum();
    for part in parts {
        for i in 0..16 {
            sums[i] += exp(part[i] - top);
        }
    }
    top + (sums.iter().sum::<f32>() + tail).ln()
}

pub(crate) fn add_scaled(out: &mut [f32], k: f32, v: &[f32]) {
    out.iter_mut().zip(v).for_each(|(o, x)| *o += k * x);
}

#[inline(always)]
fn widen_plain(row: &[i8], scale: f32, out: &mut [f32]) {
    out.iter_mut()
        .zip(row)
        .for_each(|(o, &v)| *o = v as f32 * scale);
}

fn dot_plain(a: &[f32], b: &[f32]) -> f32 {
    // Eight running sums, so the compiler can use vector registers.
    let mut sums = [0.0f32; 8];
    let ((ca, ta), (cb, tb)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    let tail: f32 = ta.iter().zip(tb).map(|(x, y)| x * y).sum();
    for (x, y) in ca.iter().zip(cb) {
        for i in 0..8 {
            sums[i] += x[i] * y[i];
        }
    }
    sums.iter().sum::<f32>() + tail
}

#[cfg(target_arch = "x86_64")]
pub(crate) fn has_avx2() -> bool {
    is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma")
}

/// Defines `$name` as `$plain`, compiled a second time for CPUs with AVX2.
macro_rules! with_avx2 {
    ($vis:vis $name:ident = $plain:ident($($arg:ident: $ty:ty),*) $(-> $ret:ty)?) => {
        $vis fn $name($($arg: $ty),*) $(-> $ret)? {
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2,fma")]
                unsafe fn fast($($arg: $ty),*) $(-> $ret)? {
                    $plain($($arg),*)
                }
                if $crate::math::has_avx2() {
                    // SAFETY: the CPU has AVX2 and FMA.
                    return unsafe { fast($($arg),*) };
                }
            }
            $plain($($arg),*)
        }
    };
}

with_avx2!(pub(crate) widen = widen_plain(row: &[i8], scale: f32, out: &mut [f32]));
with_avx2!(pub(crate) log_sum_exp = log_sum_exp_plain(v: &[f32]) -> f32);

pub(crate) fn dot(a: &[f32], b: &[f32]) -> f32 {
    #[cfg(target_arch = "x86_64")]
    if has_avx2() {
        // SAFETY: the CPU has AVX2 and FMA.
        return unsafe { dot_avx2(a, b) };
    }
    dot_plain(a, b)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn dot_avx2(a: &[f32], b: &[f32]) -> f32 {
    use std::arch::x86_64::*;
    let n = a.len().min(b.len());
    let (pa, pb) = (a.as_ptr(), b.as_ptr());
    let mut sums = [_mm256_setzero_ps(); 4];
    let mut i = 0;
    while i + 32 <= n {
        for (k, sum) in sums.iter_mut().enumerate() {
            // SAFETY: i + 32 <= n, the length of both slices.
            let (x, y) = unsafe {
                (
                    _mm256_loadu_ps(pa.add(i + 8 * k)),
                    _mm256_loadu_ps(pb.add(i + 8 * k)),
                )
            };
            *sum = _mm256_fmadd_ps(x, y, *sum);
        }
        i += 32;
    }
    let sum = _mm256_add_ps(
        _mm256_add_ps(sums[0], sums[1]),
        _mm256_add_ps(sums[2], sums[3]),
    );
    let mut parts = [0.0f32; 8];
    // SAFETY: `parts` holds eight floats.
    unsafe { _mm256_storeu_ps(parts.as_mut_ptr(), sum) };
    parts.iter().sum::<f32>() + dot_plain(&a[i..n], &b[i..n])
}

pub(crate) fn dot_i8(row: &[i8], x: &[f32]) -> f32 {
    #[cfg(target_arch = "x86_64")]
    if has_avx2() {
        // SAFETY: the CPU has AVX2 and FMA.
        return unsafe { dot_i8_avx2(row, x) };
    }
    dot_i8_plain(row, x)
}

fn dot_i8_plain(row: &[i8], x: &[f32]) -> f32 {
    let mut sums = [0.0f32; 8];
    let ((cr, tr), (cx, tx)) = (row.as_chunks::<8>(), x.as_chunks::<8>());
    let tail: f32 = tr.iter().zip(tx).map(|(&a, b)| a as f32 * b).sum();
    for (a, b) in cr.iter().zip(cx) {
        for i in 0..8 {
            sums[i] += a[i] as f32 * b[i];
        }
    }
    sums.iter().sum::<f32>() + tail
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn dot_i8_avx2(row: &[i8], x: &[f32]) -> f32 {
    use std::arch::x86_64::*;
    let n = row.len().min(x.len());
    let (pr, px) = (row.as_ptr(), x.as_ptr());
    let (mut lo, mut hi) = (_mm256_setzero_ps(), _mm256_setzero_ps());
    let mut i = 0;
    while i + 16 <= n {
        // SAFETY: i + 16 <= n, the length of both slices.
        unsafe {
            let w = _mm_loadu_si128(pr.add(i) as *const __m128i);
            let a = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(w));
            let b = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_srli_si128::<8>(w)));
            lo = _mm256_fmadd_ps(a, _mm256_loadu_ps(px.add(i)), lo);
            hi = _mm256_fmadd_ps(b, _mm256_loadu_ps(px.add(i + 8)), hi);
        }
        i += 16;
    }
    let mut parts = [0.0f32; 8];
    // SAFETY: `parts` holds eight floats.
    unsafe { _mm256_storeu_ps(parts.as_mut_ptr(), _mm256_add_ps(lo, hi)) };
    parts.iter().sum::<f32>() + dot_i8_plain(&row[i..n], &x[i..n])
}

/// `b` holds eight vectors as long as `a`, one after another.
pub(crate) fn dot8(a: &[f32], b: &[f32]) -> [f32; 8] {
    assert_eq!(b.len(), 8 * a.len());
    #[cfg(target_arch = "x86_64")]
    if has_avx2() {
        // SAFETY: the CPU has AVX2 and FMA, and `b` is eight times as long as `a`.
        return unsafe { dot8_avx2(a, b) };
    }
    std::array::from_fn(|k| dot_plain(a, &b[k * a.len()..][..a.len()]))
}

/// Each weight is loaded once for all eight vectors, which keeps both multipliers of
/// the CPU busy; one vector at a time, loading is what takes the time.
///
/// # Safety
/// The CPU must have AVX2 and FMA, and `b` must be eight times as long as `a`.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn dot8_avx2(a: &[f32], b: &[f32]) -> [f32; 8] {
    use std::arch::x86_64::*;
    let n = a.len();
    let whole = n - n % 8;
    let mut sums = [_mm256_setzero_ps(); 8];
    for i in (0..whole).step_by(8) {
        // SAFETY: i + 8 <= n, and vector k of `b` starts at k * n.
        let x = unsafe { _mm256_loadu_ps(a.as_ptr().add(i)) };
        for (k, sum) in sums.iter_mut().enumerate() {
            let y = unsafe { _mm256_loadu_ps(b.as_ptr().add(k * n + i)) };
            *sum = _mm256_fmadd_ps(x, y, *sum);
        }
    }
    std::array::from_fn(|k| {
        let mut parts = [0.0f32; 8];
        // SAFETY: `parts` holds eight floats.
        unsafe { _mm256_storeu_ps(parts.as_mut_ptr(), sums[k]) };
        let tail = dot_plain(&a[whole..], &b[k * n + whole..(k + 1) * n]);
        parts.iter().sum::<f32>() + tail
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_products_are_right_for_any_number_of_vectors() {
        let cols = 11;
        let m = Matrix {
            cols,
            scale: vec![0.5, 2.0, -1.0],
            data: (0..33).map(|i| (i * 7 % 23) as i8 - 11).collect(),
        };
        for count in 1..20 {
            let x: Vec<f32> = (0..count * cols).map(|i| (i as f32 * 0.3).sin()).collect();
            let got = m.apply(&x, &[1.0, 2.0, 3.0]);
            assert_eq!(got.len(), count * 3);
            for (t, v) in x.chunks(cols).enumerate() {
                for r in 0..3 {
                    let want: f32 = (0..cols)
                        .map(|c| m.row(r)[c] as f32 * m.scale[r] * v[c])
                        .sum::<f32>()
                        + (r + 1) as f32;
                    assert!((got[t * 3 + r] - want).abs() < 1e-3, "{count} {t} {r}");
                }
            }
        }
    }

    #[test]
    fn shared_and_few_vector_products_agree_with_the_plain_one() {
        let (rows, cols) = (300, 1100);
        let m = Matrix {
            cols,
            scale: (0..rows).map(|r| 0.01 + r as f32 * 1e-4).collect(),
            data: (0..rows * cols).map(|i| (i * 31 % 251) as i8).collect(),
        };
        for count in [1, 2, 3, 5, 8, 13] {
            let x: Vec<f32> = (0..count * cols)
                .map(|i| (i as f32 * 0.013).sin())
                .collect();
            let got = m.apply(&x, &[]);
            for (v, vector) in x.chunks(cols).enumerate() {
                for r in (0..rows).step_by(37) {
                    let want: f32 = (0..cols)
                        .map(|c| m.row(r)[c] as f32 * m.scale[r] * vector[c])
                        .sum();
                    assert!(
                        (got[v * rows + r] - want).abs() < 1e-2 * want.abs().max(1.0),
                        "{count} {v} {r}"
                    );
                }
            }
        }
        let row: Vec<i8> = (0..77).map(|i| (i * 13 % 255) as i8).collect();
        let x: Vec<f32> = (0..77).map(|i| (i as f32 * 0.21).cos()).collect();
        assert!((dot_i8(&row, &x) - dot_i8_plain(&row, &x)).abs() < 1e-3);
    }

    #[test]
    fn exp_is_close_enough() {
        for i in -860..880 {
            let x = i as f32 / 10.0;
            assert!((exp(x) / x.exp() - 1.0).abs() < 1e-5, "{x}");
        }
        assert!(exp(-1e9) < 1e-30);
    }

    #[test]
    fn fast_and_plain_products_agree() {
        let a: Vec<f32> = (0..77).map(|i| (i as f32 * 0.37).sin()).collect();
        let b: Vec<f32> = (0..77).map(|i| (i as f32 * 0.11).cos()).collect();
        assert!((dot(&a, &b) - dot_plain(&a, &b)).abs() < 1e-4);
        let many: Vec<f32> = (0..8 * 77).map(|i| (i as f32 * 0.07).sin()).collect();
        for (k, d) in dot8(&a, &many).into_iter().enumerate() {
            assert!((d - dot_plain(&a, &many[k * 77..][..77])).abs() < 1e-4);
        }
    }
}
