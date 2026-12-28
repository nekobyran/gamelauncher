//! An item entering or leaving a viewport can change the number and kinds
//! of commands. A matching clip is a safe repaint boundary if everything
//! outside it is identical and no draw state escapes either clip body.
use crate::scene::{Command, Scene};
use kurbo::{Affine, Rect};
use std::{ops::Range, sync::Arc};

fn same(old: &Command, new: &Command) -> bool {
    use Command::*;
    match (old, new) {
        (Image(a, r), Image(b, s)) => r == s && Arc::ptr_eq(&a.pixmap, &b.pixmap),
        (Shadow(a, b, c, d), Shadow(e, f, g, h)) => a == e && b == f && c == g && d == h,
        (PhysicalShadow(a, b, c, d), PhysicalShadow(e, f, g, h)) => {
            a == e && b == f && c == g && d == h
        }
        (LinearGradient(a, b, c, d, e), LinearGradient(f, g, h, i, j)) => {
            a == f && b == g && c == h && d == i && e == j
        }
        (FragmentShader(a, x), FragmentShader(b, y)) => a == b && Arc::ptr_eq(&x.0, &y.0),
        _ => super::same_layer_command(old, new),
    }
}

fn after_clip(commands: &[Command]) -> Option<&[Command]> {
    use Command::*;
    let mut clips = 1_usize;
    let mut transforms = 0_usize;
    let mut layers = 0_usize;
    for (i, command) in commands.iter().enumerate() {
        match command {
            PushClip(..) | PushClipPath(..) => clips += 1,
            PopClip => {
                clips -= 1;
                if clips == 0 {
                    return (transforms == 0 && layers == 0).then_some(&commands[i + 1..]);
                }
            }
            PushTransform(_) => transforms += 1,
            PopTransform => transforms = transforms.checked_sub(1)?,
            PushOpacity(..) => layers += 1,
            PopOpacity => layers = layers.checked_sub(1)?,
            _ => {}
        }
    }
    None
}

pub(super) fn rows(old: &Scene, new: &Scene, scale: f64, height: u16) -> Option<Range<u16>> {
    use Command::*;
    let (old, new) = (&old.commands, &new.commands);
    let mut transform = Affine::scale(scale);
    let mut transforms = Vec::new();
    let mut clips: Vec<(usize, Rect)> = Vec::new();
    let viewport = Rect::new(0., 0., 65535., f64::from(height));
    for (index, (a, b)) in old.iter().zip(new).enumerate() {
        if !same(a, b) {
            break;
        }
        let bounds = match a {
            PushTransform(next) => {
                transforms.push(transform);
                transform *= *next;
                continue;
            }
            PopTransform => {
                transform = transforms.pop()?;
                continue;
            }
            PushClip(rect, _) => rect.abs(),
            PushClipPath(path, _) => path.as_bez_path().control_box(),
            PopClip => {
                clips.pop()?;
                continue;
            }
            _ => continue,
        };
        let outer = clips.last().map_or(viewport, |(_, rect)| *rect);
        clips.push((index + 1, outer.intersect(transform.transform_rect_bbox(bounds))));
    }
    for (start, clip) in clips.into_iter().rev() {
        if !clip.is_finite() || clip.y0 <= 0. && clip.y1 >= f64::from(height) {
            continue;
        }
        let (Some(a), Some(b)) = (after_clip(&old[start..]), after_clip(&new[start..])) else {
            continue;
        };
        if a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y)) {
            let top = (clip.y0.floor() as u16).saturating_sub(2) & !3;
            let bottom = ((clip.y1.ceil() as u32).saturating_add(5) & !3)
                .min(u32::from(height)) as u16;
            return Some(top.min(bottom)..bottom);
        }
    }
    None
}
