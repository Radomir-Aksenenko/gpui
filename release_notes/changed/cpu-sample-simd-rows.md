CPU renderer: `u32` row mixing now processes 4-pixel SIMD tails after 16-pixel blocks, and 2x `u32` halving uses byte-lane averaging so LLVM emits vector `pavgb`/`urhadd` instructions.
