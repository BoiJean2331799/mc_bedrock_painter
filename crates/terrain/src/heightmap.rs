//! Heightmaps: a grid of numbers, one per column of the world, read from a PNG image.
//!
//! Grey 8-bit images give 256 steps of height and 16-bit images give 65,536, so 16-bit
//! images make smooth slopes while 8-bit images can show terraces once stretched.
//! Colour images are read as the average of red, green and blue; alpha is ignored.

use std::fmt;
use std::fs::File;
use std::io::{BufReader, BufWriter, Seek};
use std::path::Path;

use rayon::prelude::*;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Png(String),
    Empty,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "file error: {e}"),
            Error::Png(e) => write!(f, "not a PNG image I can read: {e}"),
            Error::Empty => write!(f, "the image has no pixels"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

/// A heightmap. Values keep the image's own units: 0 to 255 for 8-bit, 0 to 65,535 for 16-bit.
#[derive(Clone, Debug)]
pub struct Heightmap {
    pub width: usize,
    pub height: usize,
    /// 8 or 16; images with fewer bits per pixel are widened to 8.
    pub bit_depth: u8,
    /// The largest value this kind of image can hold (255 or 65,535).
    pub max_value: f32,
    values: Vec<f32>,
}

impl Heightmap {
    /// Makes a heightmap from values in row order (x first, then y).
    pub fn from_values(width: usize, height: usize, max_value: f32, values: Vec<f32>) -> Self {
        assert_eq!(values.len(), width * height, "one value per pixel");
        let bit_depth = if max_value > 255.0 { 16 } else { 8 };
        Heightmap {
            width,
            height,
            bit_depth,
            max_value,
            values,
        }
    }

    pub fn load_png(path: &Path) -> Result<Self, Error> {
        Self::read_png(BufReader::new(File::open(path)?))
    }

    pub fn read_png(reader: impl std::io::BufRead + Seek) -> Result<Self, Error> {
        let mut decoder = png::Decoder::new(reader);
        // Palette images become colours and 1, 2 and 4-bit grey becomes 8-bit; 16-bit stays.
        decoder.set_transformations(png::Transformations::EXPAND);
        let mut reader = decoder.read_info().map_err(|e| Error::Png(e.to_string()))?;
        let size = reader
            .output_buffer_size()
            .ok_or_else(|| Error::Png("image is too large".into()))?;
        let mut buf = vec![0; size];
        let info = reader
            .next_frame(&mut buf)
            .map_err(|e| Error::Png(e.to_string()))?;
        let (width, height) = (info.width as usize, info.height as usize);
        if width == 0 || height == 0 {
            return Err(Error::Empty);
        }
        let sixteen = info.bit_depth == png::BitDepth::Sixteen;
        let channels = info.color_type.samples();
        let bytes = if sixteen { 2 } else { 1 };
        let colour = matches!(
            info.color_type,
            png::ColorType::Rgb | png::ColorType::Rgba | png::ColorType::Indexed
        );
        let sample = |row: &[u8], i: usize| -> f32 {
            if sixteen {
                f32::from(u16::from_be_bytes([row[i * 2], row[i * 2 + 1]]))
            } else {
                f32::from(row[i])
            }
        };
        let mut values = Vec::with_capacity(width * height);
        for row in buf[..info.buffer_size()]
            .chunks(info.line_size)
            .take(height)
        {
            for x in 0..width {
                let first = x * channels;
                let v = if colour {
                    (sample(row, first) + sample(row, first + 1) + sample(row, first + 2)) / 3.0
                } else {
                    sample(row, first)
                };
                values.push(v);
            }
        }
        debug_assert_eq!(values.len(), width * height, "{bytes} bytes per sample");
        Ok(Heightmap {
            width,
            height,
            bit_depth: if sixteen { 16 } else { 8 },
            max_value: if sixteen { 65535.0 } else { 255.0 },
            values,
        })
    }

    /// Writes a 16-bit grey PNG. Values are rounded and clamped to 0 to 65,535.
    pub fn save_png16(&self, path: &Path) -> Result<(), Error> {
        let file = BufWriter::new(File::create(path)?);
        let mut encoder = png::Encoder::new(file, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Sixteen);
        let mut writer = encoder
            .write_header()
            .map_err(|e| Error::Png(e.to_string()))?;
        let scale = 65535.0 / self.max_value;
        let data: Vec<u8> = self
            .values
            .iter()
            .flat_map(|v| ((v * scale).round().clamp(0.0, 65535.0) as u16).to_be_bytes())
            .collect();
        writer
            .write_image_data(&data)
            .map_err(|e| Error::Png(e.to_string()))?;
        writer.finish().map_err(|e| Error::Png(e.to_string()))
    }

    /// The value at a pixel; positions outside the image take the nearest edge pixel.
    pub fn get(&self, x: isize, y: isize) -> f32 {
        let x = x.clamp(0, self.width as isize - 1) as usize;
        let y = y.clamp(0, self.height as isize - 1) as usize;
        self.values[y * self.width + x]
    }

    pub fn values(&self) -> &[f32] {
        &self.values
    }

    /// The lowest and highest value in the image.
    pub fn range(&self) -> (f32, f32) {
        self.values
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)))
    }

    /// How many different values the image uses. Few values (under a few hundred) over a
    /// tall range of blocks give visible steps; a blur smooths them.
    pub fn distinct_values(&self) -> usize {
        let mut seen: Vec<u32> = self.values.iter().map(|v| v.to_bits()).collect();
        seen.par_sort_unstable();
        seen.dedup();
        seen.len()
    }

    /// A copy at another size. Growing uses bilinear interpolation, so slopes stay smooth;
    /// shrinking averages every pixel that falls inside a new one, so no detail is skipped.
    pub fn resized(&self, width: usize, height: usize) -> Self {
        assert!(width > 0 && height > 0, "size must not be zero");
        // Rows first, then columns.
        let rows: Vec<f32> = self
            .values
            .par_chunks(self.width)
            .flat_map_iter(|row| resample_line(row, width))
            .collect();
        let columns: Vec<Vec<f32>> = (0..width)
            .into_par_iter()
            .map(|x| {
                let column: Vec<f32> = (0..self.height).map(|y| rows[y * width + x]).collect();
                resample_line(&column, height)
            })
            .collect();
        let mut values = vec![0.0; width * height];
        for (x, column) in columns.iter().enumerate() {
            for (y, v) in column.iter().enumerate() {
                values[y * width + x] = *v;
            }
        }
        Heightmap {
            width,
            height,
            values,
            ..*self
        }
    }

    /// A smoothed copy: three passes of a box blur of `radius` pixels, which is close to a
    /// Gaussian blur. Radius 0 returns the image unchanged.
    pub fn blurred(&self, radius: usize) -> Self {
        if radius == 0 {
            return self.clone();
        }
        let mut values = self.values.clone();
        for _ in 0..3 {
            values = box_blur_rows(&values, self.width, radius);
            values = transpose(&values, self.width, self.height);
            values = box_blur_rows(&values, self.height, radius);
            values = transpose(&values, self.height, self.width);
        }
        Heightmap {
            values,
            ..self.clone()
        }
    }
}

/// Resamples one line of values to `n` values, keeping pixel centres lined up.
fn resample_line(src: &[f32], n: usize) -> Vec<f32> {
    let m = src.len();
    if n == m {
        return src.to_vec();
    }
    if n > m {
        let step = m as f32 / n as f32;
        return (0..n)
            .map(|i| {
                let pos = ((i as f32 + 0.5) * step - 0.5).clamp(0.0, (m - 1) as f32);
                let i0 = pos.floor() as usize;
                let i1 = (i0 + 1).min(m - 1);
                let t = pos - i0 as f32;
                src[i0] * (1.0 - t) + src[i1] * t
            })
            .collect();
    }
    // Shrinking: each new pixel covers `scale` old pixels, the end ones only in part.
    let scale = m as f64 / n as f64;
    (0..n)
        .map(|i| {
            let start = i as f64 * scale;
            let end = start + scale;
            let mut sum = 0.0;
            let mut j = start.floor() as usize;
            while (j as f64) < end && j < m {
                let covered = (end.min(j as f64 + 1.0) - start.max(j as f64)).max(0.0);
                sum += f64::from(src[j]) * covered;
                j += 1;
            }
            (sum / scale) as f32
        })
        .collect()
}

/// Box blur along each row, with edges repeating the edge pixel.
fn box_blur_rows(values: &[f32], width: usize, radius: usize) -> Vec<f32> {
    let r = radius as isize;
    let size = (2 * radius + 1) as f32;
    values
        .par_chunks(width)
        .flat_map_iter(|row| {
            let at = |i: isize| row[i.clamp(0, width as isize - 1) as usize];
            let mut sum: f32 = (-r..=r).map(at).sum();
            let mut out = Vec::with_capacity(width);
            for x in 0..width as isize {
                out.push(sum / size);
                sum += at(x + r + 1) - at(x - r);
            }
            out
        })
        .collect()
}

fn transpose(values: &[f32], width: usize, height: usize) -> Vec<f32> {
    let mut out = vec![0.0; values.len()];
    for y in 0..height {
        for x in 0..width {
            out[x * height + y] = values[y * width + x];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_bytes(
        width: u32,
        height: u32,
        depth: png::BitDepth,
        color: png::ColorType,
        data: &[u8],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut e = png::Encoder::new(&mut out, width, height);
            e.set_color(color);
            e.set_depth(depth);
            let mut w = e.write_header().unwrap();
            w.write_image_data(data).unwrap();
        }
        out
    }

    #[test]
    fn reads_8_bit_grey() {
        let bytes = png_bytes(
            3,
            2,
            png::BitDepth::Eight,
            png::ColorType::Grayscale,
            &[0, 10, 255, 5, 6, 7],
        );
        let h = Heightmap::read_png(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(
            (h.width, h.height, h.bit_depth, h.max_value),
            (3, 2, 8, 255.0)
        );
        assert_eq!(h.get(2, 0), 255.0);
        assert_eq!(h.get(1, 1), 6.0);
        assert_eq!(h.range(), (0.0, 255.0));
        assert_eq!(h.distinct_values(), 6);
    }

    #[test]
    fn reads_16_bit_grey_big_endian() {
        let data = [0x01, 0x02, 0xFF, 0xFF];
        let bytes = png_bytes(
            2,
            1,
            png::BitDepth::Sixteen,
            png::ColorType::Grayscale,
            &data,
        );
        let h = Heightmap::read_png(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!((h.bit_depth, h.max_value), (16, 65535.0));
        assert_eq!(h.get(0, 0), 258.0);
        assert_eq!(h.get(1, 0), 65535.0);
    }

    #[test]
    fn reads_colour_as_the_average_and_ignores_alpha() {
        let data = [30, 60, 90, 0, 200, 200, 200, 255];
        let bytes = png_bytes(2, 1, png::BitDepth::Eight, png::ColorType::Rgba, &data);
        let h = Heightmap::read_png(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(h.get(0, 0), 60.0);
        assert_eq!(h.get(1, 0), 200.0);
    }

    #[test]
    fn saves_and_reloads_16_bit() {
        let h = Heightmap::from_values(2, 2, 65535.0, vec![0.0, 1000.0, 40000.0, 65535.0]);
        let path = std::env::temp_dir().join(format!("terrain-png-{}.png", std::process::id()));
        h.save_png16(&path).unwrap();
        let back = Heightmap::load_png(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(back.values(), h.values());
    }

    #[test]
    fn growing_is_smooth_and_keeps_flat_areas_flat() {
        let flat = Heightmap::from_values(4, 4, 255.0, vec![9.0; 16]);
        assert!(
            flat.resized(10, 7)
                .values()
                .iter()
                .all(|&v| (v - 9.0).abs() < 1e-4)
        );
        let ramp = Heightmap::from_values(2, 1, 255.0, vec![0.0, 100.0]);
        let big = ramp.resized(8, 1);
        let v = big.values();
        assert!(v.windows(2).all(|w| w[1] >= w[0]), "{v:?}");
        assert_eq!((v[0], v[7]), (0.0, 100.0));
    }

    #[test]
    fn shrinking_averages() {
        let h = Heightmap::from_values(4, 2, 255.0, vec![0.0, 2.0, 4.0, 6.0, 0.0, 2.0, 4.0, 6.0]);
        let small = h.resized(2, 1);
        assert_eq!(small.values(), &[1.0, 5.0]);
        // A 3 to 2 shrink splits the middle pixel between both.
        let h = Heightmap::from_values(3, 1, 255.0, vec![0.0, 3.0, 6.0]);
        let v = h.resized(2, 1);
        assert!(
            (v.values()[0] - 1.0).abs() < 1e-5 && (v.values()[1] - 5.0).abs() < 1e-5,
            "{v:?}"
        );
    }

    #[test]
    fn blur_keeps_the_average_of_a_flat_image_and_softens_a_step() {
        let mut values = vec![0.0; 20 * 20];
        for y in 0..20 {
            for x in 10..20 {
                values[y * 20 + x] = 100.0;
            }
        }
        let h = Heightmap::from_values(20, 20, 255.0, values);
        let b = h.blurred(2);
        let (left, right) = (b.get(9, 10), b.get(10, 10));
        assert!(
            left > 0.0 && left < 50.0 && right > 50.0 && right < 100.0,
            "{left} {right}"
        );
        assert_eq!(b.get(0, 0), 0.0);
        assert!((b.get(19, 19) - 100.0).abs() < 1e-3);
    }
}
