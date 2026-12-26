//! Makes a WebM file that was cut short readable.

const EBML: [u8; 4] = [0x1a, 0x45, 0xdf, 0xa3];
const SEGMENT: [u8; 4] = [0x18, 0x53, 0x80, 0x67];

/// The Segment element, which holds the whole song, says how long it is, and readers reject a file that ends sooner.
/// Gives it the "unknown size" that live streams use, in place. Does nothing to other files.
pub fn forget_length(file: &mut [u8]) {
    if let Some((at, width)) = segment_size(file) {
        // All bits after the length marker set
        file[at] = 0xff >> (width - 1);
        file[at + 1..at + width].fill(0xff);
    }
}

/// Where the size of the Segment is, and how many bytes it takes.
fn segment_size(file: &[u8]) -> Option<(usize, usize)> {
    let (header, width) = size(file.strip_prefix(&EBML)?)?;
    let segment = usize::try_from(header).ok()?.checked_add(EBML.len() + width)?;
    let rest = file.get(segment..)?.strip_prefix(&SEGMENT)?;
    let (_, width) = size(rest)?;
    Some((segment + SEGMENT.len(), width))
}

/// An EBML size: the count of leading zeros is the count of extra bytes.
fn size(bytes: &[u8]) -> Option<(u64, usize)> {
    let first = *bytes.first().filter(|&&it| it != 0)?;
    let width = first.leading_zeros() as usize + 1;
    let rest = bytes.get(1..width)?;
    // Widens before the shift, which is by 8 for the longest form
    let start = u64::from(first) & (0xff >> width);
    let value = rest.iter().fold(start, |sum, &b| sum << 8 | u64::from(b));
    Some((value, width))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(size: &[u8]) -> Vec<u8> {
        let header = [0x83, 1, 2, 3];
        [&EBML, &header[..], &SEGMENT, size, b"data"].concat()
    }

    #[test]
    fn the_segment_gets_an_unknown_size_of_the_same_width() {
        for (size, unknown) in [
            (&[0x01, 0, 0, 0, 0, 0x4d, 0xe3, 0xf5][..], &[0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff][..]),
            (&[0x10, 0x20, 0x30, 0x40], &[0x1f, 0xff, 0xff, 0xff]),
            (&[0x85], &[0xff]),
        ] {
            let mut bytes = file(size);
            forget_length(&mut bytes);
            assert_eq!(bytes, file(unknown));
        }
    }

    #[test]
    fn anything_else_is_left_alone() {
        let whole = file(&[0x01, 0, 0, 0, 0, 0, 0, 4]);
        for end in 0..13 {
            let mut bytes = whole[..end].to_vec();
            forget_length(&mut bytes);
            assert_eq!(bytes, whole[..end]);
        }
        let mut other = b"\0\0\0\x18ftypdash".to_vec();
        forget_length(&mut other);
        assert_eq!(other, b"\0\0\0\x18ftypdash");
        let mut huge = [&EBML[..], &[0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]].concat();
        forget_length(&mut huge);
        assert_eq!(huge[5..], [0xff; 7]);
    }
}
