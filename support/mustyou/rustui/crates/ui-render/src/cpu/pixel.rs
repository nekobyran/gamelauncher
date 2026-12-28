//! Exact straight-to-premultiplied RGBA8 conversion for Android surfaces.

/// Convert straight RGBA8 to opaque, premultiplied RGBA8 for Android buffers.
///
/// Every output channel is `floor(channel * alpha / 255)` and alpha is 255,
/// matching the native Android host's existing pixel contract byte for byte.
pub fn straight_rgba_to_premultiplied_opaque_rgba(input: &[u8], output: &mut [u8]) {
    let pixels = input.len().min(output.len()) / 4;
    // SAFETY: the output slice has at least `pixels * 4` initialized bytes.
    unsafe {
        premultiply_opaque_rgba_raw(input, output.as_mut_ptr(), pixels);
    }
}

/// Write straight-to-premultiplied opaque RGBA into uninitialized output.
///
/// Native graphics buffers may start uninitialized. The kernel writes every
/// byte of each complete pixel it processes and never reads the output first.
pub fn straight_rgba_to_premultiplied_opaque_rgba_uninit(
    input: &[u8],
    output: &mut [std::mem::MaybeUninit<u8>],
) {
    let pixels = input.len().min(output.len()) / 4;
    // SAFETY: the output has room for `pixels * 4` bytes and every one is
    // written before the caller can observe it as initialized.
    unsafe {
        premultiply_opaque_rgba_raw(input, output.as_mut_ptr().cast::<u8>(), pixels);
    }
}

unsafe fn premultiply_opaque_rgba_raw(input: &[u8], output: *mut u8, pixels: usize) {
    let bytes = pixels * 4;
    let input = &input[..bytes];
    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("avx2") {
            // SAFETY: input has `bytes` readable bytes and output has `bytes`
            // writable bytes; the AVX2 kernel only touches this prefix.
            unsafe {
                rgba_to_premultiplied_opaque_rgba_avx2(input, output, bytes);
            }
            return;
        }
        // SAFETY: as above; SSE2 is guaranteed on x86_64.
        unsafe {
            rgba_to_premultiplied_opaque_rgba_sse2(input, output, bytes);
        }
        return;
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        #[cfg(target_arch = "aarch64")]
        let pixel = {
            // SAFETY: both slices contain complete pixels; the kernel rounds
            // the processed pixel count down to eight-pixel groups.
            unsafe {
                rgba_to_premultiplied_opaque_rgba_neon(input, output, bytes);
            }
            pixels & !7
        };
        #[cfg(not(target_arch = "aarch64"))]
        let pixel = 0_usize;
        for index in pixel..pixels {
            let offset = index * 4;
            let alpha = u32::from(input[offset + 3]);
            let scale = |channel: u8| {
                let product = u32::from(channel) * alpha;
                ((product + 1 + (product >> 8)) >> 8) as u8
            };
            // SAFETY: `index < pixels`, so all four output bytes are in bounds.
            unsafe {
                output.add(offset).write(scale(input[offset]));
                output.add(offset + 1).write(scale(input[offset + 1]));
                output.add(offset + 2).write(scale(input[offset + 2]));
                output.add(offset + 3).write(255);
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn rgba_to_premultiplied_opaque_rgba_avx2(input: &[u8], output: *mut u8, len: usize) {
    use std::arch::x86_64::{
        __m128i, _mm_loadu_si128, _mm_or_si128, _mm_packus_epi16, _mm_set1_epi32, _mm_storeu_si128,
        _mm256_add_epi16, _mm256_castsi256_si128, _mm256_cvtepu8_epi16, _mm256_extracti128_si256,
        _mm256_mullo_epi16, _mm256_set1_epi16, _mm256_shufflehi_epi16, _mm256_shufflelo_epi16,
        _mm256_srli_epi16,
    };
    let one = _mm256_set1_epi16(1);
    let opaque = _mm_set1_epi32(i32::from_ne_bytes([0, 0, 0, 255]));
    let mut offset = 0_usize;
    while offset + 16 <= len {
        // SAFETY: the loop condition keeps both 16-byte accesses in bounds.
        unsafe {
            let packed = _mm256_cvtepu8_epi16(_mm_loadu_si128(
                input.as_ptr().add(offset).cast::<__m128i>(),
            ));
            let alpha = _mm256_shufflehi_epi16::<0xFF>(_mm256_shufflelo_epi16::<0xFF>(packed));
            let product = _mm256_mullo_epi16(packed, alpha);
            let divided = _mm256_srli_epi16(
                _mm256_add_epi16(
                    _mm256_add_epi16(product, one),
                    _mm256_srli_epi16::<8>(product),
                ),
                8,
            );
            let low = _mm256_castsi256_si128(divided);
            let high = _mm256_extracti128_si256::<1>(divided);
            let narrowed = _mm_or_si128(_mm_packus_epi16(low, high), opaque);
            _mm_storeu_si128(output.add(offset).cast::<__m128i>(), narrowed);
        }
        offset += 16;
    }
    // SAFETY: the caller supplied a writable output prefix of `len` bytes.
    unsafe {
        premultiply_opaque_rgba_tail(input, output, offset, len);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn rgba_to_premultiplied_opaque_rgba_sse2(input: &[u8], output: *mut u8, len: usize) {
    use std::arch::x86_64::{
        __m128i, _mm_add_epi16, _mm_loadu_si128, _mm_mullo_epi16, _mm_or_si128, _mm_packus_epi16,
        _mm_set1_epi16, _mm_set1_epi32, _mm_setzero_si128, _mm_shufflehi_epi16,
        _mm_shufflelo_epi16, _mm_srli_epi16, _mm_storeu_si128, _mm_unpackhi_epi8,
        _mm_unpacklo_epi8,
    };
    let zero = _mm_setzero_si128();
    let one = _mm_set1_epi16(1);
    let opaque = _mm_set1_epi32(i32::from_ne_bytes([0, 0, 0, 255]));
    let mut offset = 0_usize;
    while offset + 16 <= len {
        // SAFETY: the loop condition keeps both 16-byte accesses in bounds.
        unsafe {
            let bytes = _mm_loadu_si128(input.as_ptr().add(offset).cast::<__m128i>());
            let first = _mm_unpacklo_epi8(bytes, zero);
            let second = _mm_unpackhi_epi8(bytes, zero);
            let first_alpha = _mm_shufflehi_epi16::<0xFF>(_mm_shufflelo_epi16::<0xFF>(first));
            let second_alpha = _mm_shufflehi_epi16::<0xFF>(_mm_shufflelo_epi16::<0xFF>(second));
            let first_product = _mm_mullo_epi16(first, first_alpha);
            let second_product = _mm_mullo_epi16(second, second_alpha);
            let first_divided = _mm_srli_epi16(
                _mm_add_epi16(
                    _mm_add_epi16(first_product, one),
                    _mm_srli_epi16::<8>(first_product),
                ),
                8,
            );
            let second_divided = _mm_srli_epi16(
                _mm_add_epi16(
                    _mm_add_epi16(second_product, one),
                    _mm_srli_epi16::<8>(second_product),
                ),
                8,
            );
            let narrowed = _mm_or_si128(_mm_packus_epi16(first_divided, second_divided), opaque);
            _mm_storeu_si128(output.add(offset).cast::<__m128i>(), narrowed);
        }
        offset += 16;
    }
    // SAFETY: the caller supplied a writable output prefix of `len` bytes.
    unsafe {
        premultiply_opaque_rgba_tail(input, output, offset, len);
    }
}

#[cfg(target_arch = "x86_64")]
unsafe fn premultiply_opaque_rgba_tail(
    input: &[u8],
    output: *mut u8,
    mut offset: usize,
    len: usize,
) {
    while offset + 4 <= len {
        let alpha = u32::from(input[offset + 3]);
        let scale = |channel: u8| {
            let product = u32::from(channel) * alpha;
            ((product + 1 + (product >> 8)) >> 8) as u8
        };
        // SAFETY: the loop condition leaves four output bytes in the caller's
        // validated prefix.
        unsafe {
            output.add(offset).write(scale(input[offset]));
            output.add(offset + 1).write(scale(input[offset + 1]));
            output.add(offset + 2).write(scale(input[offset + 2]));
            output.add(offset + 3).write(255);
        }
        offset += 4;
    }
}

#[cfg(target_arch = "aarch64")]
unsafe fn rgba_to_premultiplied_opaque_rgba_neon(input: &[u8], output: *mut u8, len: usize) {
    use std::arch::aarch64::{
        uint8x8_t, uint8x8x4_t, uint16x8_t, vld4_u8, vmovl_u8, vmovn_u16, vmulq_u16, vshrq_n_u16,
        vst4_u8,
    };
    let one = unsafe { std::arch::aarch64::vdupq_n_u16(1) };
    let mut offset = 0_usize;
    while offset + 32 <= len {
        // SAFETY: the loop condition keeps each 32-byte four-channel load and
        // store inside both slices.
        let channels: uint8x8x4_t = unsafe { vld4_u8(input.as_ptr().add(offset).cast::<u8>()) };
        let divide = |channel: uint8x8_t, alpha: uint16x8_t| -> uint8x8_t {
            unsafe {
                let product = vmulq_u16(vmovl_u8(channel), alpha);
                let quotient = vshrq_n_u16(
                    std::arch::aarch64::vaddq_u16(
                        std::arch::aarch64::vaddq_u16(product, one),
                        vshrq_n_u16::<8>(product),
                    ),
                    8,
                );
                vmovn_u16(quotient)
            }
        };
        let alpha = unsafe { vmovl_u8(channels.3) };
        let converted: uint8x8x4_t = uint8x8x4_t {
            0: divide(channels.0, alpha),
            1: divide(channels.1, alpha),
            2: divide(channels.2, alpha),
            3: unsafe { std::arch::aarch64::vdup_n_u8(255) },
        };
        unsafe {
            vst4_u8(output.add(offset), converted);
        }
        offset += 32;
    }
    while offset + 4 <= len {
        let alpha = u32::from(input[offset + 3]);
        let scale = |channel: u8| {
            let product = u32::from(channel) * alpha;
            ((product + 1 + (product >> 8)) >> 8) as u8
        };
        // SAFETY: the loop condition leaves four bytes inside the prefix.
        unsafe {
            output.add(offset).write(scale(input[offset]));
            output.add(offset + 1).write(scale(input[offset + 1]));
            output.add(offset + 2).write(scale(input[offset + 2]));
            output.add(offset + 3).write(255);
        }
        offset += 4;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        straight_rgba_to_premultiplied_opaque_rgba,
        straight_rgba_to_premultiplied_opaque_rgba_uninit,
    };

    fn reference(input: &[u8]) -> Vec<u8> {
        let mut output = vec![0; input.len()];
        for (source, target) in input.chunks_exact(4).zip(output.chunks_exact_mut(4)) {
            let alpha = u32::from(source[3]);
            for channel in 0..3 {
                target[channel] = (u32::from(source[channel]) * alpha / 255) as u8;
            }
            target[3] = 255;
        }
        output
    }

    #[test]
    fn android_premultiply_matches_division_for_every_channel_alpha_pair() {
        let mut input = Vec::with_capacity(256 * 256 * 4);
        for alpha in 0..=255_u8 {
            for channel in 0..=255_u8 {
                input.extend_from_slice(&[channel, channel, channel, alpha]);
            }
        }
        let expected = reference(&input);
        let mut output = vec![0; input.len()];
        straight_rgba_to_premultiplied_opaque_rgba(&input, &mut output);
        assert_eq!(output, expected);
    }

    #[test]
    fn android_premultiply_handles_vector_bodies_and_tails() {
        let input: Vec<u8> = (0..(96 * 4))
            .map(|index| ((index * 73 + index / 4 * 19) & 255) as u8)
            .collect();
        for pixels in 0..96 {
            let bytes = pixels * 4;
            let expected = reference(&input[..bytes]);
            let mut output = vec![0xAA; bytes + 7];
            straight_rgba_to_premultiplied_opaque_rgba(&input[..bytes], &mut output);
            assert_eq!(&output[..bytes], expected, "pixel count {pixels}");
            assert_eq!(&output[bytes..], &[0xAA; 7]);
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn android_premultiply_sse2_kernel_matches_division() {
        let input: Vec<u8> = (0..(64 * 4))
            .map(|index| ((index * 29 + index / 4 * 47) & 255) as u8)
            .collect();
        let expected = reference(&input);
        let mut output = vec![0; input.len()];
        // SAFETY: SSE2 is guaranteed on x86_64 and both slices contain whole
        // pixels; the kernel processes only complete 16-byte groups.
        unsafe {
            super::rgba_to_premultiplied_opaque_rgba_sse2(
                &input,
                output.as_mut_ptr(),
                output.len(),
            );
        }
        assert_eq!(output, expected);
    }

    #[test]
    fn android_premultiply_initializes_uninitialized_output() {
        let input: Vec<u8> = (0..(67 * 4))
            .map(|index| ((index * 41 + index / 4 * 23) & 255) as u8)
            .collect();
        let expected = reference(&input);
        let mut output = [std::mem::MaybeUninit::<u8>::uninit(); 67 * 4];
        straight_rgba_to_premultiplied_opaque_rgba_uninit(&input, &mut output);
        // SAFETY: the function wrote every complete pixel in this prefix.
        let actual =
            unsafe { std::slice::from_raw_parts(output.as_ptr().cast::<u8>(), output.len()) };
        assert_eq!(actual, expected);
    }
}
