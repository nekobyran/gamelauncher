//! Pure string helpers adapted from Material Plus UI 1.14.0.
//!
//! Fixed upstream source:
//! https://github.com/jooy2/material-plus-ui/tree/f902907a7ad84e6ec865da54fdeb30e5701bc1ea
//! - `lib/src/internal/scramble.dart` L84-118 (`splitParts`)
//! - `lib/src/components/animate_counter/mp_animate_counter.dart` L142-166 (`_groupedNumber`)
//! - `lib/src/components/animate_typing/mp_animate_typing.dart` L202, L221-235, L407 (grapheme slicing)
//! - `lib/src/components/animate_scramble/mp_animate_scramble.dart` L167-195 (`_scrambled`)
//! - `lib/src/components/animate_split/mp_animate_split.dart` L156-167, L266-277 (grapheme runs)
//!
//! MIT License
//!
//! Copyright (c) 2026 CDGet (https://cdget.com).
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE

use unicode_segmentation::UnicodeSegmentation;

/// Formats a number like `animate_counter`'s `_groupedNumber`.
///
/// Finite values are rounded to at most three fractional digits, trailing
/// fractional zeros are removed, and the integer part uses comma grouping.
/// A value that rounds to zero has no leading minus sign. Non-finite values use
/// Rust's `f64` display form (`NaN`, `inf`, or `-inf`).
#[must_use]
pub fn grouped_number(value: f64) -> String {
    if !value.is_finite() {
        return value.to_string();
    }

    let negative = value < 0.0;
    let fixed = format!("{:.3}", value.abs());
    let (whole, fraction) = fixed.split_once('.').unwrap_or((fixed.as_str(), ""));
    let fraction = fraction.trim_end_matches('0');

    let mut grouped = String::with_capacity(whole.len() + whole.len() / 3 + fraction.len() + 1);

    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }

    if !fraction.is_empty() {
        grouped.push('.');
        grouped.push_str(fraction);
    }

    if negative && grouped != "0" {
        grouped.insert(0, '-');
    }

    grouped
}

/// Splits text into the pieces used by `animate_split`.
///
/// Grapheme clusters are never split. With `by_character` off, whitespace is
/// attached to the preceding word. With `by_character` on, each non-whitespace
/// grapheme becomes a piece while whitespace remains attached to the piece
/// before it. Leading or whitespace-only text remains present in the result.
#[must_use]
pub fn split_text(text: &str, by_character: bool) -> Vec<String> {
    let mut parts = Vec::new();
    let mut buffer = String::new();
    let mut after_space = false;

    for character in text.graphemes(true) {
        if character.trim().is_empty() {
            buffer.push_str(character);
            after_space = true;
            continue;
        }

        if after_space || (by_character && !buffer.is_empty()) {
            if !buffer.is_empty() {
                parts.push(std::mem::take(&mut buffer));
            }
            after_space = false;
        }

        buffer.push_str(character);
    }

    if !buffer.is_empty() {
        parts.push(buffer);
    }

    parts
}

/// Produces one deterministic scrambled frame from `animate_scramble`.
///
/// `tick` is the current deterministic beat index replacing the timer-derived
/// beat in the upstream implementation. `spread` is clamped to `0..=1`.
/// Graphemes settle from left to right according to `progress`. Unsettled
/// graphemes use the upstream position-and-beat alphabet index. An empty
/// alphabet leaves the text unchanged.
#[must_use]
pub fn scramble(text: &str, alphabet: &str, progress: f64, spread: f64, tick: usize) -> String {
    let graphemes: Vec<&str> = text.graphemes(true).collect();
    let alphabet: Vec<&str> = alphabet.graphemes(true).collect();

    if alphabet.is_empty() {
        return text.to_owned();
    }

    let share = spread.clamp(0.0, 1.0);
    let mut output = String::with_capacity(text.len());

    for (index, grapheme) in graphemes.iter().enumerate() {
        let place = if graphemes.len() > 1 {
            index as f64 / (graphemes.len() - 1) as f64
        } else {
            0.0
        };

        if progress >= place * share + (1.0 - share) {
            output.push_str(grapheme);
        } else {
            let noise_index = index
                .wrapping_mul(2_654_435_761)
                .wrapping_add(tick.wrapping_mul(40_503))
                % alphabet.len();
            output.push_str(alphabet[noise_index]);
        }
    }

    output
}

/// Counts Unicode extended grapheme clusters in `text`.
#[must_use]
pub fn grapheme_count(text: &str) -> usize {
    text.graphemes(true).count()
}

/// Returns the prefix containing the first `n` grapheme clusters of `text`.
///
/// `n` is clamped to the grapheme count, so zero and empty text return `""`
/// and any larger value returns all of `text`.
#[must_use]
pub fn prefix(text: &str, n: usize) -> &str {
    text.grapheme_indices(true)
        .nth(n)
        .map_or(text, |(index, _)| &text[..index])
}
