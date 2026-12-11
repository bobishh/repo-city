use super::*;
use ::image::{RgbaImage, imageops};

const VIEW_HEIGHT: u32 = HEIGHT - 96;

enum Row {
    Text {
        value: String,
        size: f32,
        ink: [f32; 3],
    },
    Picture(RgbaImage),
}

pub(super) struct Page {
    title: String,
    rows: Vec<(f32, Row)>,
    height: f32,
}

impl Page {
    pub(super) fn new(title: &str) -> Self {
        Self {
            title: title.into(),
            rows: Vec::new(),
            height: 12.,
        }
    }

    pub(super) fn gap(&mut self, height: f32) {
        self.height += height;
    }

    pub(super) fn text(&mut self, value: &str, size: f32, ink: [f32; 3], code: bool) {
        let capacity = (948. / (size * 0.62)) as usize;
        for line in value.split('\n') {
            let mut remaining = line;
            loop {
                let hard_end = remaining
                    .char_indices()
                    .nth(capacity)
                    .map_or(remaining.len(), |(end, _)| end);
                let end = if code || hard_end == remaining.len() {
                    hard_end
                } else {
                    remaining[..hard_end]
                        .rfind(char::is_whitespace)
                        .filter(|end| *end > 0)
                        .unwrap_or(hard_end)
                };
                let (row, rest) = remaining.split_at(end);
                self.rows.push((
                    self.height,
                    Row::Text {
                        value: row.into(),
                        size,
                        ink,
                    },
                ));
                self.height += size + 5.;
                remaining = if code { rest } else { rest.trim_start() };
                if remaining.is_empty() {
                    break;
                }
            }
        }
    }

    pub(super) fn picture(&mut self, image: Image, height_limit: u32) {
        let (width, height) = (image.width(), image.height());
        let Some(image) = image
            .data
            .and_then(|bytes| RgbaImage::from_raw(width, height, bytes))
        else {
            return;
        };
        let scale = (948. / width as f32)
            .min(height_limit as f32 / height as f32)
            .min(1.5);
        let resized = imageops::resize(
            &image,
            (width as f32 * scale).round().max(1.) as u32,
            (height as f32 * scale).round().max(1.) as u32,
            imageops::FilterType::Triangle,
        );
        let height = resized.height();
        self.rows.push((self.height, Row::Picture(resized)));
        self.height += height as f32;
    }

    pub(super) fn scroll_limit(&self) -> f32 {
        (self.height + 10. - VIEW_HEIGHT as f32).max(0.)
    }

    pub(super) fn image(&self, set: &WorldSet, offset: f32, sky: bool) -> Image {
        let mut result = heading(set, &self.title, sky).image();
        let mut body = code_texture::Canvas::new(WIDTH - 8, VIEW_HEIGHT);
        if !sky {
            body.rect(0, 0, WIDTH - 8, VIEW_HEIGHT, background(set));
        }
        let mut pictures = Vec::new();
        for (top, row) in &self.rows {
            let y = top - offset;
            if y >= VIEW_HEIGHT as f32 {
                break;
            }
            match row {
                Row::Text { value, size, ink } if y + size + 5. > 0. => {
                    if sky {
                        body.text(value, 31., y + size + 1., *size, |_| [0.22, 0.16, 0.15]);
                    }
                    body.text(value, 30., y + size, *size, |_| *ink);
                }
                Row::Picture(image) if y + image.height() as f32 > 0. => {
                    pictures.push((y.round() as i64, image));
                }
                _ => {}
            }
        }
        let limit = self.scroll_limit();
        if limit > 0. {
            let track = (VIEW_HEIGHT - 20) as f32;
            let height = (track * VIEW_HEIGHT as f32 / (VIEW_HEIGHT as f32 + limit)).max(24.);
            let top = 10. + offset / limit * (track - height);
            body.rect(WIDTH - 25, 10, 5, track as u32, [37, 66, 72]);
            body.rect(
                WIDTH - 25,
                top.round() as u32,
                5,
                height.round() as u32,
                [105, 177, 168],
            );
        }
        let mut body = body.image().data.unwrap();
        let mut frame = result.data.take().unwrap();
        if sky {
            sky_alpha(&mut body);
            sky_alpha(&mut frame);
        }
        let mut body = RgbaImage::from_raw(WIDTH - 8, VIEW_HEIGHT, body).unwrap();
        for (y, picture) in pictures {
            let x = i64::from((body.width() - picture.width()) / 2);
            imageops::overlay(&mut body, picture, x, y);
        }
        let mut frame = RgbaImage::from_raw(WIDTH, HEIGHT, frame).unwrap();
        imageops::replace(&mut frame, &body, 4, 92);
        result.data = Some(frame.into_raw());
        result
    }
}

pub(super) fn heading(set: &WorldSet, title: &str, sky: bool) -> code_texture::Canvas {
    if sky {
        let mut frame = code_texture::Canvas::new(WIDTH, HEIGHT);
        frame.sky_heading(title, 24., 73.);
        frame
    } else {
        canvas(set, title)
    }
}

fn sky_alpha(rgba: &mut [u8]) {
    for pixel in rgba.chunks_exact_mut(4) {
        let strength = pixel[0].max(pixel[1]).max(pixel[2]);
        if strength == 0 {
            continue;
        }
        let alpha = (f32::from(strength) * 1.24).round().min(255.);
        for channel in &mut pixel[..3] {
            *channel = (f32::from(*channel) / alpha * 255.).round().min(255.) as u8;
        }
        pixel[3] = alpha as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrolling_moves_the_sky_text_with_a_clear_background() {
        let set = WorldSet::load(None).unwrap();
        let mut page = Page::new("Feature plan");
        for index in 0..36 {
            page.text(&format!("Task {index} · verify this line"), 27., INK, false);
        }
        let start = page.image(&set, 0., true).data.unwrap();
        let end = page.image(&set, page.scroll_limit(), true).data.unwrap();
        assert_eq!(&start[0..4], &[0, 0, 0, 0]);
        assert_eq!(
            &start[..(WIDTH * 92 * 4) as usize],
            &end[..(WIDTH * 92 * 4) as usize]
        );
        assert_ne!(start, end);
        assert!(start.chunks_exact(4).any(|pixel| pixel[3] > 220));
    }
}
