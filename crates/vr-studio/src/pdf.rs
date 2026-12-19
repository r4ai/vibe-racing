//! Pictures of the screen as the pages of one PDF: the debrief to print or
//! send, each tab a page. A picture a page, fit to A4 across; nothing but
//! the pictures, so no font is needed.

use std::io::Write;

/// A4 across, in points.
pub const PAGE: (f64, f64) = (842.0, 595.0);

/// One picture: its size in pixels and its pixels, 4 bytes each (RGBA).
pub struct Picture<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

/// Where a picture of `w` × `h` pixels sits on the page: its size and its
/// lower left corner, in points, as large as fits and centred.
pub fn fit(w: u32, h: u32) -> (f64, f64, f64, f64) {
    let (pw, ph) = PAGE;
    let s = (pw / f64::from(w)).min(ph / f64::from(h));
    let (iw, ih) = (f64::from(w) * s, f64::from(h) * s);
    (iw, ih, (pw - iw) / 2.0, (ph - ih) / 2.0)
}

/// The pixels without their alpha, deflated: the image as a PDF keeps it.
fn image(p: &Picture) -> Vec<u8> {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    for px in p.rgba.as_chunks::<4>().0 {
        // Into a Vec: cannot fail.
        let _ = z.write_all(&px[..3]);
    }
    z.finish().unwrap_or_default()
}

/// The pictures as a PDF, a page each.
pub fn write(pictures: &[Picture]) -> Vec<u8> {
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets: Vec<usize> = Vec::new();
    // Objects: 1 catalog, 2 pages, then per picture a page, its content
    // and its image.
    let n = pictures.len();
    let page_id = |k: usize| 3 + 3 * k;
    let mut object = |out: &mut Vec<u8>, body: &[u8]| {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", offsets.len()).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    object(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids: Vec<String> = (0..n).map(|k| format!("{} 0 R", page_id(k))).collect();
    object(
        &mut out,
        format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")).as_bytes(),
    );
    for (k, p) in pictures.iter().enumerate() {
        let (content, img) = (page_id(k) + 1, page_id(k) + 2);
        object(
            &mut out,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] \
                 /Resources << /XObject << /Im {img} 0 R >> >> /Contents {content} 0 R >>",
                PAGE.0, PAGE.1
            )
            .as_bytes(),
        );
        let (w, h, x, y) = fit(p.width, p.height);
        let draw = format!("q {w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm /Im Do Q");
        object(
            &mut out,
            format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()).as_bytes(),
        );
        let data = image(p);
        let mut body = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} \
             /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
            p.width,
            p.height,
            data.len()
        )
        .into_bytes();
        body.extend_from_slice(&data);
        body.extend_from_slice(b"\nendstream");
        object(&mut out, &body);
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes(),
    );
    for o in &offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn a_picture_fills_the_page_across_or_down_centred() {
        // Wider than A4: across, centred down.
        let (w, h, x, y) = fit(1684, 595);
        assert_eq!((w, h, x), (842.0, 297.5, 0.0));
        assert_eq!(y, 148.75);
        // Taller: down, centred across.
        let (w, h, x, y) = fit(100, 595);
        assert_eq!((w, h, y), (100.0, 595.0, 0.0));
        assert_eq!(x, 371.0);
    }

    #[test]
    fn each_picture_is_a_page_its_pixels_kept() {
        let red = [255u8, 0, 0, 255, 0, 255, 0, 128];
        let blue = [0u8, 0, 255, 255];
        let pdf = write(&[
            Picture {
                width: 2,
                height: 1,
                rgba: &red,
            },
            Picture {
                width: 1,
                height: 1,
                rgba: &blue,
            },
        ]);
        // Byte offsets: the image data is not text.
        let find = |n: &str, from: usize| {
            pdf[from..]
                .windows(n.len())
                .position(|w| w == n.as_bytes())
                .map(|i| i + from)
        };
        let ascii = |a: usize, b: usize| std::str::from_utf8(&pdf[a..b]).unwrap().to_string();
        let has = |n: &str| find(n, 0).is_some();
        assert!(pdf.starts_with(b"%PDF-1.4\n"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        assert!(has("/Type /Pages /Kids [3 0 R 6 0 R] /Count 2"));
        // Each page draws its own picture through its own contents.
        assert!(has("/XObject << /Im 5 0 R >> >> /Contents 4 0 R"));
        assert!(has("/XObject << /Im 8 0 R >> >> /Contents 7 0 R"));
        assert!(has("/Width 2 /Height 1"));
        assert!(has("/Width 1 /Height 1"));
        // The cross-reference names where each object starts.
        let sx = find("startxref\n", 0).unwrap() + 10;
        let xref: usize = ascii(sx, find("\n", sx).unwrap()).parse().unwrap();
        let table = ascii(xref, sx);
        assert!(table.starts_with("xref\n0 9\n"), "{table}");
        let at: Vec<usize> = table
            .lines()
            .skip(3)
            .take(8)
            .map(|l| l[..10].parse().unwrap())
            .collect();
        assert_eq!(at.len(), 8);
        for (k, o) in at.iter().enumerate() {
            let head = format!("{} 0 obj\n", k + 1);
            assert_eq!(
                &pdf[*o..*o + head.len()],
                head.as_bytes(),
                "object {}",
                k + 1
            );
        }
        // The first image inflates back to its pixels without the alpha.
        let image = find("/Subtype /Image", 0).unwrap();
        let l = find("/Length ", image).unwrap() + 8;
        let len: usize = ascii(l, find(" ", l).unwrap()).parse().unwrap();
        let start = find("stream\n", image).unwrap() + 7;
        let mut px = Vec::new();
        flate2::read::ZlibDecoder::new(&pdf[start..start + len])
            .read_to_end(&mut px)
            .unwrap();
        assert_eq!(px, [255, 0, 0, 0, 255, 0]);
        assert_eq!(&pdf[start + len..start + len + 10], b"\nendstream");
        // The page draws it as large as fits.
        let (w, h, x, y) = fit(2, 1);
        assert!(has(&format!(
            "stream\nq {w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm /Im Do Q\nendstream"
        )));
        // No pictures: a PDF of no pages.
        let none = String::from_utf8_lossy(&write(&[])).to_string();
        assert!(none.contains("/Kids [] /Count 0"));
    }
}
