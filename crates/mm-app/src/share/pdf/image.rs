//! Images as PDF objects: pixels compressed as JPEG or Flate, with a soft mask for see-through
//! ones.

/// An image ready for the PDF: its pixels compressed (JPEG for an opaque photo, else Flate)
/// and its alpha as a Flate soft mask when it has see-through pixels. Only these bytes are kept
/// until the file is written, never the decoded pixels.
pub(super) struct Encoded {
    w: u32,
    h: u32,
    data: Vec<u8>,
    filter: &'static str,
    mask: Option<Vec<u8>>,
}

/// `rgba` (`w` × `h`) encoded for the PDF. `photo`: an opaque picture may be stored as JPEG.
pub(super) fn encode_image(w: u32, h: u32, rgba: &[u8], photo: bool) -> Option<Encoded> {
    let px = (w as usize).checked_mul(h as usize)?;
    if w == 0 || h == 0 || rgba.len() < px.checked_mul(4)? {
        return None;
    }
    let mut rgb = Vec::with_capacity(px * 3);
    let mut alpha = Vec::with_capacity(px);
    for p in rgba[..px * 4].as_chunks::<4>().0 {
        rgb.extend_from_slice(&p[..3]);
        alpha.push(p[3]);
    }
    let opaque = alpha.iter().all(|a| *a == 255);
    let mask = (!opaque).then(|| rune_deflate::compress_zlib(&alpha, 6));
    if photo
        && opaque
        && let Ok(jpeg) = rune::encode_jpeg_rgb8(w, h, &rgb, 85)
    {
        return Some(Encoded {
            w,
            h,
            data: jpeg,
            filter: "DCTDecode",
            mask,
        });
    }
    Some(Encoded {
        w,
        h,
        data: rune_deflate::compress_zlib(&rgb, 6),
        filter: "FlateDecode",
        mask,
    })
}

impl Encoded {
    /// The bytes it adds to the file.
    pub(super) fn len(&self) -> usize {
        self.data.len() + self.mask.as_ref().map_or(0, Vec::len)
    }

    /// Writes the image's objects (its mask first) and returns the image's object number.
    pub(super) fn write(self, obj: &mut dyn FnMut(Vec<u8>) -> usize) -> usize {
        let (w, h) = (self.w, self.h);
        let object = |dict: String, filter: &str, data: &[u8]| {
            let mut out = format!(
                "<< {dict}/Length {} /Filter /{filter} >>\nstream\n",
                data.len()
            )
            .into_bytes();
            out.extend_from_slice(data);
            out.extend_from_slice(b"\nendstream");
            out
        };
        let mask = match &self.mask {
            Some(m) => {
                let n = obj(object(
                    format!(
                        "/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 8 "
                    ),
                    "FlateDecode",
                    m,
                ));
                format!("/SMask {n} 0 R ")
            }
            None => String::new(),
        };
        obj(object(
            format!(
                "/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 {mask}"
            ),
            self.filter,
            &self.data,
        ))
    }
}

/// [`encode_image`] written at once: the image's object number.
pub(in crate::share) fn image_object(
    w: u32,
    h: u32,
    rgba: &[u8],
    photo: bool,
    obj: &mut dyn FnMut(Vec<u8>) -> usize,
) -> Option<usize> {
    Some(encode_image(w, h, rgba, photo)?.write(obj))
}
