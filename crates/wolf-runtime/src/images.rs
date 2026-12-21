use std::collections::HashMap;
use std::sync::Arc;

use tiny_skia::{ColorU8, Pixmap};

use crate::files::{Files, normalize};

/// Decoded game images, keyed by normalized path. Each file is decoded once; a file
/// that is missing or undecodable is reported once and then stays `None`.
#[derive(Default)]
pub struct Images {
    cache: HashMap<String, Option<Arc<Pixmap>>>,
}

impl Images {
    pub fn get(&mut self, files: &dyn Files, path: &str) -> Option<&Arc<Pixmap>> {
        if path.is_empty() {
            return None;
        }
        self.cache.entry(normalize(path)).or_insert_with(|| load(files, path).map(Arc::new)).as_ref()
    }
}

fn load(files: &dyn Files, path: &str) -> Option<Pixmap> {
    let Some(bytes) = files.read(path) else {
        tracing::warn!(path, "image not found");
        return None;
    };
    let rgba = match image::load_from_memory(&bytes) {
        Ok(img) => img.into_rgba8(),
        Err(e) => {
            tracing::warn!(path, error = %e, "image not decodable");
            return None;
        }
    };
    let mut pixmap = Pixmap::new(rgba.width(), rgba.height())?;
    for (dst, src) in pixmap.pixels_mut().iter_mut().zip(rgba.pixels()) {
        let [r, g, b, a] = src.0;
        *dst = ColorU8::from_rgba(r, g, b, a).premultiply();
    }
    Some(pixmap)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;

    use super::Images;

    /// PNG bytes of a `w`x`h` image filled by `color(x, y)`.
    pub(crate) fn png(w: u32, h: u32, color: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let img = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba(color(x, y)));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).expect("encode png");
        out.into_inner()
    }

    #[test]
    fn decodes_and_caches() {
        let files = HashMap::from([("a/b.png".to_string(), png(2, 1, |x, _| [x as u8 * 255, 0, 0, 255]))]);
        let mut images = Images::default();
        let img = images.get(&files, "A\\B.png").expect("decoded");
        assert_eq!((img.width(), img.height()), (2, 1));
        assert_eq!(img.pixel(1, 0).map(|p| p.red()), Some(255));
        assert!(images.get(&files, "a/b.png").is_some());
    }

    #[test]
    fn missing_or_broken_is_none() {
        let files = HashMap::from([("bad.png".to_string(), vec![1, 2, 3])]);
        let mut images = Images::default();
        assert!(images.get(&files, "bad.png").is_none());
        assert!(images.get(&files, "nope.png").is_none());
        assert!(images.get(&files, "").is_none());
    }
}
