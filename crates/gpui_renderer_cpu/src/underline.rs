use crate::DamageRegion;
use gpui::Underline;

use crate::{
    Canvas,
    blend::{self, Wash},
    renderer::covered,
};

pub(crate) fn draw(underline: &Underline, canvas: &mut Canvas<'_>, region: DamageRegion) {
    let area = covered(&underline.bounds, &underline.content_mask, region);
    let color = blend::color(underline.color);
    // Older underline shaders pass the color's alpha as part of the coverage
    // as well as multiplying by it in blend_color.
    #[cfg(gpui_double_underline_alpha)]
    let color = [color[0], color[1], color[2], color[3] * color[3]];
    if area.is_empty() || color[3] == 0.0 {
        return;
    }
    if !underline.wavy.as_bool() {
        let wash = Wash::new(color);
        for (_, row) in canvas.rows(area) {
            wash.blend(row);
        }
        return;
    }

    // Follows `fs_underline` in the shaders of `gpui_renderer_wgpu`.
    const CHUNK: usize = 64;
    let height = underline.bounds.size.height.as_f32();
    let origin = underline.bounds.origin.map(|position| position.as_f32());
    let wave_thickness = underline.wave_thickness.as_f32();
    let half_thickness = underline.thickness.as_f32() * 0.5;
    let frequency = std::f32::consts::TAU * wave_thickness / height;
    let amplitude = wave_thickness * 0.8 / height;
    let step = f64::from(frequency) / f64::from(height);
    let (step_sin, step_cos) = step.sin_cos();
    let amp_freq = f64::from(amplitude) * f64::from(frequency);
    let mut middle = [0.0f32; CHUNK];
    let mut closer = [0.0f32; CHUNK];
    let mut weights = [0u16; CHUNK];
    let mut x = area.left;
    while x < area.right {
        let len = (area.right - x).min(CHUNK as i32) as usize;
        // Resync with sin_cos once per chunk so angle recurrence matches direct evaluation.
        let angle = f64::from(x as f32 + 0.5 - origin.x) / f64::from(height) * f64::from(frequency);
        let (mut sine, mut cosine) = angle.sin_cos();
        for i in 0..len {
            let slope = cosine * amp_freq;
            middle[i] = (sine * f64::from(amplitude)) as f32;
            closer[i] = (1.0 / (1.0 + slope * slope).sqrt()) as f32;
            let next_sin = sine * step_cos + cosine * step_sin;
            let next_cos = cosine * step_cos - sine * step_sin;
            sine = next_sin;
            cosine = next_cos;
        }
        for y in area.top..area.bottom {
            let from_middle = (y as f32 + 0.5 - origin.y) / height - 0.5;
            for i in 0..len {
                let distance =
                    ((from_middle - middle[i]) * closer[i] * height).abs() - half_thickness;
                weights[i] = blend::weight((0.5 - distance).clamp(0.0, 1.0) * color[3]);
            }
            blend::blend_mask(canvas.pixels_from(x, y), color, &weights[..len]);
        }
        x += len as i32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Bounds, ContentMask, ScaledPixels, point, size};

    fn draw_reference(underline: &Underline, canvas: &mut Canvas<'_>, region: DamageRegion) {
        let area = covered(&underline.bounds, &underline.content_mask, region);
        let color = blend::color(underline.color);
        #[cfg(gpui_double_underline_alpha)]
        let color = [color[0], color[1], color[2], color[3] * color[3]];
        if area.is_empty() || color[3] == 0.0 || !underline.wavy.as_bool() {
            return;
        }
        let height = underline.bounds.size.height.as_f32();
        let origin = underline.bounds.origin.map(|position| position.as_f32());
        let wave_thickness = underline.wave_thickness.as_f32();
        let half_thickness = underline.thickness.as_f32() * 0.5;
        let frequency = std::f32::consts::TAU * wave_thickness / height;
        let amplitude = wave_thickness * 0.8 / height;
        let wave = (area.left..area.right)
            .map(|x| {
                let (sine, cosine) = ((x as f32 + 0.5 - origin.x) / height * frequency).sin_cos();
                let slope = cosine * amplitude * frequency;
                (sine * amplitude, 1.0 / (1.0 + slope * slope).sqrt())
            })
            .collect::<Vec<_>>();
        let mut weights = Vec::with_capacity(wave.len());
        for y in area.top..area.bottom {
            let from_middle = (y as f32 + 0.5 - origin.y) / height - 0.5;
            weights.clear();
            weights.extend(wave.iter().map(|(middle, closer)| {
                let distance = ((from_middle - middle) * closer * height).abs() - half_thickness;
                blend::weight((0.5 - distance).clamp(0.0, 1.0) * color[3])
            }));
            blend::blend_mask(canvas.pixels_from(area.left, y), color, &weights);
        }
    }

    #[test]
    fn wavy_underline_matches_direct_evaluation() {
        let (canvas_w, canvas_h) = (260usize, 32usize);
        let region = DamageRegion {
            left: 0,
            top: 0,
            right: canvas_w as i32,
            bottom: canvas_h as i32,
        };
        let mask = ContentMask {
            bounds: Bounds::new(
                point(ScaledPixels(0.0), ScaledPixels(0.0)),
                size(ScaledPixels(canvas_w as f32), ScaledPixels(canvas_h as f32)),
            ),
        };
        for &(origin_x, origin_y, width, height, wave_thickness, thickness, alpha) in &[
            (0.0f32, 0.0f32, 20.0f32, 6.0f32, 2.0f32, 1.5f32, 1.0f32),
            (3.25, 2.5, 64.0, 6.0, 2.0, 1.5, 0.8),
            (7.5, 4.0, 65.0, 4.5, 1.5, 1.0, 0.6),
            (1.0, 1.25, 240.0, 9.0, 3.0, 2.0, 1.0),
            (12.75, 5.5, 199.0, 7.5, 2.5, 1.75, 0.9),
        ] {
            let mut color: gpui::Hsla = gpui::rgb(0xd05050).into();
            color.a = alpha;
            let underline = Underline {
                order: 0,
                wave_thickness: ScaledPixels(wave_thickness),
                bounds: Bounds::new(
                    point(ScaledPixels(origin_x), ScaledPixels(origin_y)),
                    size(ScaledPixels(width), ScaledPixels(height)),
                ),
                content_mask: mask,
                color,
                thickness: ScaledPixels(thickness),
                wavy: true.into(),
            };
            let mut actual = vec![0xff10_2030u32; canvas_w * canvas_h];
            let mut expected = actual.clone();
            draw(
                &underline,
                &mut Canvas::new(&mut actual, canvas_w, canvas_h),
                region,
            );
            draw_reference(
                &underline,
                &mut Canvas::new(&mut expected, canvas_w, canvas_h),
                region,
            );
            let max_diff = actual
                .iter()
                .zip(&expected)
                .flat_map(|(a, b)| {
                    a.to_le_bytes()
                        .into_iter()
                        .zip(b.to_le_bytes())
                        .map(|(x, y)| x.abs_diff(y))
                })
                .max()
                .unwrap_or(0);
            assert!(
                max_diff == 0,
                "max channel diff {max_diff} for origin=({origin_x},{origin_y}) width={width} h={height}"
            );
        }
    }
}
