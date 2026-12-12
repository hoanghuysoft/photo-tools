//! Walk JPEG markers so tests can show a lossless crop copied quantization
//! tables, Huffman tables, and APP segments instead of re-encoding them.

/// Payloads of every `marker` segment (the bytes after the 2-byte length).
pub fn marker_payloads(jpeg: &[u8], marker: u8) -> Vec<&[u8]> {
    let mut out = Vec::new();
    if jpeg.len() < 4 || jpeg[0] != 0xFF || jpeg[1] != 0xD8 {
        return out;
    }
    let mut i = 2usize;
    while i + 1 < jpeg.len() {
        if jpeg[i] != 0xFF {
            break;
        }
        while i < jpeg.len() && jpeg[i] == 0xFF {
            i += 1;
        }
        if i >= jpeg.len() {
            break;
        }
        let kind = jpeg[i];
        i += 1;
        if kind == 0xD9 {
            break;
        }
        if kind == 0x01 || (0xD0..=0xD7).contains(&kind) {
            continue;
        }
        if i + 2 > jpeg.len() {
            break;
        }
        let len = u16::from_be_bytes([jpeg[i], jpeg[i + 1]]) as usize;
        if len < 2 || i + len > jpeg.len() {
            break;
        }
        if kind == marker {
            out.push(&jpeg[i + 2..i + len]);
        }
        i += len;
        if kind == 0xDA {
            // Entropy-coded scan. Skip stuffed 0xFF00 and restart markers.
            while i + 1 < jpeg.len() {
                if jpeg[i] == 0xFF {
                    let next = jpeg[i + 1];
                    if next != 0x00 && !(0xD0..=0xD7).contains(&next) {
                        break;
                    }
                    i += 2;
                } else {
                    i += 1;
                }
            }
        }
    }
    out
}

pub fn quant_tables(jpeg: &[u8]) -> Vec<Vec<u8>> {
    marker_payloads(jpeg, 0xDB)
        .into_iter()
        .map(|payload| payload.to_vec())
        .collect()
}

pub fn huffman_tables(jpeg: &[u8]) -> Vec<Vec<u8>> {
    marker_payloads(jpeg, 0xC4)
        .into_iter()
        .map(|payload| payload.to_vec())
        .collect()
}

/// APP0 through APP15 payloads, in file order. EXIF is APP1, ICC is APP2.
pub fn app_segments(jpeg: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    for marker in 0xE0..=0xEF {
        for payload in marker_payloads(jpeg, marker) {
            out.push((marker, payload.to_vec()));
        }
    }
    out
}
