// SPDX-License-Identifier: AGPL-3.0-or-later
//! How fast could one token of a 4B model be, if everything but the weight
//! matrices were free? Runs only the matrix multiplications of Qwen3 4B, on
//! random 4-bit weights, with a hand-written AVX-512 VNNI kernel. Also measures
//! plain memory read speed, which no engine can beat.
//!
//! Throwaway: x86-64 with AVX-512 VNNI only.

use std::arch::x86_64::*;
use std::hint::{black_box, spin_loop};
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::time::{Duration, Instant};

/// Rows handled together, one per 32-bit lane.
const ROWS: usize = 16;
/// Columns that share one scale, as in GGUF Q4_0.
const COLS: usize = 32;

/// How far ahead of the kernel to ask for weights, in bytes.
const PREFETCH: usize = 4096;

/// 16 rows by 32 columns: 4.5 bits a weight, the same density as Q4_0.
#[repr(C, align(32))]
#[derive(Clone, Copy)]
struct Block {
    scales: [u16; ROWS],
    nibbles: [u8; ROWS * COLS / 2],
}

struct Matrix {
    cols: usize,
    blocks: Vec<Block>,
}

/// Activations as signed bytes, 32 to a scale, with each block's sum.
struct Input {
    bytes: Vec<i8>,
    scales: Vec<f32>,
    sums: Vec<i32>,
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn random_matrix(rows: usize, cols: usize, rng: &mut Random) -> Matrix {
    assert!(rows.is_multiple_of(ROWS) && cols.is_multiple_of(COLS));
    let blocks = (0..rows / ROWS * (cols / COLS))
        .map(|_| {
            let mut b = Block {
                scales: [0; ROWS],
                nibbles: [0; ROWS * COLS / 2],
            };
            // Half floats between 2^-7 and 2^-6.
            b.scales.fill_with(|| 0x2000 | (rng.next() as u16 & 0x3ff));
            for eight in b.nibbles.chunks_exact_mut(8) {
                eight.copy_from_slice(&rng.next().to_le_bytes());
            }
            b
        })
        .collect();
    Matrix { cols, blocks }
}

fn random_input(cols: usize, rng: &mut Random) -> Input {
    let bytes: Vec<i8> = (0..cols)
        .map(|_| (rng.next() % 255) as u8 as i8)
        .map(|v| v.max(-127))
        .collect();
    let sums = bytes
        .chunks_exact(COLS)
        .map(|c| c.iter().map(|&v| i32::from(v)).sum())
        .collect();
    Input {
        bytes,
        scales: vec![0.01; cols / COLS],
        sums,
    }
}

fn half_to_f32(h: u16) -> f32 {
    // Normal, positive halves only: that is all `random_matrix` makes.
    f32::from_bits(((u32::from(h) >> 10) + 112) << 23 | (u32::from(h) & 0x3ff) << 13)
}

/// Column `c` of row `r` inside a block. Every 64 bytes hold two groups of
/// four columns: one in the low nibbles, one in the high.
fn weight(b: &Block, r: usize, c: usize) -> i32 {
    let group = c / 4;
    let byte = b.nibbles[group / 2 * 64 + r * 4 + c % 4];
    i32::from(if group.is_multiple_of(2) {
        byte & 15
    } else {
        byte >> 4
    }) - 8
}

fn multiply_scalar(m: &Matrix, x: &Input, group: usize) -> [f32; ROWS] {
    let per_row = m.cols / COLS;
    let mut out = [0f32; ROWS];
    for (i, b) in m.blocks[group * per_row..][..per_row].iter().enumerate() {
        for (r, out) in out.iter_mut().enumerate() {
            let dot: i32 = (0..COLS)
                .map(|c| weight(b, r, c) * i32::from(x.bytes[i * COLS + c]))
                .sum();
            *out += dot as f32 * half_to_f32(b.scales[r]) * x.scales[i];
        }
    }
    out
}

/// # Safety
/// The CPU must have AVX-512 F, BW and VNNI.
#[target_feature(enable = "avx512f,avx512bw,avx512vnni,f16c")]
unsafe fn multiply(m: &Matrix, x: &Input, group: usize) -> [f32; ROWS] {
    let per_row = m.cols / COLS;
    let blocks = &m.blocks[group * per_row..][..per_row];
    assert!(x.bytes.len() == m.cols && x.scales.len() == per_row && x.sums.len() == per_row);
    let low = _mm512_set1_epi8(15);
    let mut sum = _mm512_setzero_ps();
    for (i, b) in blocks.iter().enumerate() {
        // SAFETY: every read stays inside `b` or inside the lengths asserted above.
        unsafe {
            // Wrapping: near the end this points past the blocks, which a prefetch may.
            let ahead = std::ptr::from_ref(b).cast::<i8>().wrapping_add(PREFETCH);
            for line in 0..5 {
                _mm_prefetch::<_MM_HINT_T0>(ahead.wrapping_add(line * 64));
            }
            let xs = x.bytes.as_ptr().add(i * COLS).cast::<i32>();
            // Weights are stored plus 8, so take 8 times the input back out.
            let mut dot = _mm512_set1_epi32(-8 * x.sums[i]);
            for pair in 0..4 {
                let packed = _mm512_loadu_si512(b.nibbles.as_ptr().add(pair * 64).cast());
                let even = _mm512_and_si512(packed, low);
                let odd = _mm512_and_si512(_mm512_srli_epi16::<4>(packed), low);
                dot = _mm512_dpbusd_epi32(
                    dot,
                    even,
                    _mm512_set1_epi32(xs.add(pair * 2).read_unaligned()),
                );
                dot = _mm512_dpbusd_epi32(
                    dot,
                    odd,
                    _mm512_set1_epi32(xs.add(pair * 2 + 1).read_unaligned()),
                );
            }
            let scale = _mm512_cvtph_ps(_mm256_loadu_si256(b.scales.as_ptr().cast()));
            let scale = _mm512_mul_ps(scale, _mm512_set1_ps(x.scales[i]));
            sum = _mm512_fmadd_ps(_mm512_cvtepi32_ps(dot), scale, sum);
        }
    }
    let mut out = [0f32; ROWS];
    // SAFETY: `out` is 16 floats.
    unsafe { _mm512_storeu_ps(out.as_mut_ptr(), sum) };
    out
}

struct SpinBarrier {
    threads: usize,
    waiting: AtomicUsize,
    round: AtomicUsize,
}

impl SpinBarrier {
    fn wait(&self) {
        let round = self.round.load(Acquire);
        if self.waiting.fetch_add(1, AcqRel) + 1 == self.threads {
            self.waiting.store(0, Release);
            self.round.fetch_add(1, AcqRel);
        } else {
            while self.round.load(Acquire) == round {
                spin_loop();
            }
        }
    }
}

/// Runs every matrix in order, as an engine must, with all threads meeting
/// between matrices. Returns seconds per token.
fn seconds_per_token(model: &[Matrix], inputs: &[Input], threads: usize, tokens: usize) -> f64 {
    let barrier = SpinBarrier {
        threads,
        waiting: AtomicUsize::new(0),
        round: AtomicUsize::new(0),
    };
    let start = Instant::now();
    std::thread::scope(|s| {
        for t in 0..threads {
            let barrier = &barrier;
            s.spawn(move || {
                for _ in 0..tokens {
                    for m in model {
                        let x = inputs
                            .iter()
                            .find(|x| x.bytes.len() == m.cols)
                            .expect("an input per width");
                        let groups = m.blocks.len() / (m.cols / COLS);
                        for g in groups * t / threads..groups * (t + 1) / threads {
                            // SAFETY: `main` checked the CPU features.
                            black_box(unsafe { multiply(m, x, g) });
                        }
                        barrier.wait();
                    }
                }
            });
        }
    });
    start.elapsed().as_secs_f64() / tokens as f64
}

/// Bytes per second when all threads only read the weights.
fn read_speed(model: &[Matrix], threads: usize, passes: usize) -> f64 {
    let start = Instant::now();
    std::thread::scope(|s| {
        for t in 0..threads {
            s.spawn(move || {
                for _ in 0..passes {
                    for m in model {
                        let n = m.blocks.len();
                        let part = &m.blocks[n * t / threads..n * (t + 1) / threads];
                        // SAFETY: `main` checked the CPU features.
                        black_box(unsafe { read_all(part) });
                    }
                }
            });
        }
    });
    let bytes: usize = model.iter().map(|m| size_of_val(&m.blocks[..])).sum();
    (bytes * passes) as f64 / start.elapsed().as_secs_f64()
}

/// # Safety
/// The CPU must have AVX-512 F.
#[target_feature(enable = "avx512f")]
unsafe fn read_all(blocks: &[Block]) -> i64 {
    let vectors = size_of_val(blocks) / 64;
    let p = blocks.as_ptr().cast::<__m512i>();
    let mut sums = [_mm512_setzero_si512(); 4];
    for i in (0..vectors / 4 * 4).step_by(4) {
        for (k, sum) in sums.iter_mut().enumerate() {
            // SAFETY: `i + k` is below `vectors`, which fits in the slice.
            *sum = _mm512_add_epi64(*sum, unsafe { _mm512_loadu_si512(p.add(i + k)) });
        }
    }
    sums.into_iter().map(|s| _mm512_reduce_add_epi64(s)).sum()
}

fn main() {
    assert!(
        is_x86_feature_detected!("avx512vnni")
            && is_x86_feature_detected!("avx512bw")
            && is_x86_feature_detected!("f16c"),
        "this prototype needs a CPU with AVX-512 VNNI"
    );
    let mut rng = Random(0x9e37_79b9_7f4a_7c15);

    // The fast kernel must give the slow one's answer before its speed means anything.
    let small = random_matrix(64, 2560, &mut rng);
    let input = random_input(2560, &mut rng);
    for g in 0..4 {
        // SAFETY: features checked above.
        let fast = unsafe { multiply(&small, &input, g) };
        for (f, s) in fast.iter().zip(multiply_scalar(&small, &input, g)) {
            assert!(
                (f - s).abs() <= 1e-3 * s.abs().max(1.0),
                "kernel is wrong: {f} against {s}"
            );
        }
    }

    // Qwen3 4B: 36 layers, then the output matrix. (rows, columns)
    let layer = [
        (4096, 2560),
        (1024, 2560),
        (1024, 2560),
        (2560, 4096),
        (9728, 2560),
        (9728, 2560),
        (2560, 9728),
    ];
    let mut model = Vec::new();
    for _ in 0..36 {
        model.extend(layer.map(|(r, c)| random_matrix(r, c, &mut rng)));
    }
    model.push(random_matrix(151_936, 2560, &mut rng));
    let inputs: Vec<Input> = [2560, 4096, 9728].map(|c| random_input(c, &mut rng)).into();
    let bytes: usize = model.iter().map(|m| size_of_val(&m.blocks[..])).sum();
    println!("weights: {:.2} GB", bytes as f64 / 1e9);

    let most = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut threads = 1;
    while threads <= most {
        seconds_per_token(&model, &inputs, threads, 1);
        let runs: Vec<f64> = (0..3)
            .map(|_| seconds_per_token(&model, &inputs, threads, 8))
            .collect();
        let best = runs.iter().copied().fold(f64::MAX, f64::min);
        let worst = runs.iter().copied().fold(0.0, f64::max);
        println!(
            "{threads} threads: kernel {:.1} to {:.1} tokens/s ({:.1} GB/s), plain read {:.1} GB/s",
            1.0 / worst,
            1.0 / best,
            bytes as f64 / best / 1e9,
            read_speed(&model, threads, 8) / 1e9
        );
        std::thread::sleep(Duration::from_millis(200));
        threads *= 2;
    }
}
