//! MS-OVBA compressed containers, section 2.4.1.
use super::invalid;
use std::io;

pub fn decompress(input: &[u8], limit: usize) -> io::Result<Vec<u8>> {
    if input.first() != Some(&1) {
        return Err(invalid("invalid compressed VBA signature"));
    }
    let mut output = Vec::new();
    let mut pos = 1;
    while pos < input.len() {
        let header = input
            .get(pos..pos + 2)
            .ok_or_else(|| invalid("truncated VBA chunk"))?;
        let header = u16::from_le_bytes([header[0], header[1]]);
        let end = pos + usize::from(header & 0xfff) + 3;
        if header & 0x7000 != 0x3000 || end > input.len() {
            return Err(invalid("invalid VBA chunk header"));
        }
        pos += 2;
        let base = output.len();
        if header & 0x8000 == 0 {
            if end - pos != 4096 || limit.saturating_sub(base) < 4096 {
                return Err(invalid("invalid raw VBA chunk"));
            }
            output.extend_from_slice(&input[pos..end]);
            pos = end;
            continue;
        }
        while pos < end {
            let flags = input[pos];
            pos += 1;
            for bit in 0..8 {
                if pos == end {
                    break;
                }
                let used = output.len() - base;
                if flags & (1 << bit) == 0 {
                    if used == 4096 || output.len() == limit {
                        return Err(invalid("VBA output limit"));
                    }
                    output.push(input[pos]);
                    pos += 1;
                } else {
                    if used == 0 || pos + 2 > end {
                        return Err(invalid("invalid VBA copy token"));
                    }
                    let token = usize::from(u16::from_le_bytes([input[pos], input[pos + 1]]));
                    pos += 2;
                    let offset_bits = ((usize::BITS - (used - 1).leading_zeros()) as usize).max(4);
                    let length_bits = 16 - offset_bits;
                    let offset = (token >> length_bits) + 1;
                    let length = (token & ((1 << length_bits) - 1)) + 3;
                    if offset > used
                        || used + length > 4096
                        || length > limit.saturating_sub(output.len())
                    {
                        return Err(invalid("invalid VBA copy distance or expansion"));
                    }
                    for _ in 0..length {
                        output.push(output[output.len() - offset]);
                    }
                }
            }
        }
        let chunk_len = output.len() - base;
        if chunk_len == 0 || (pos < input.len() && chunk_len != 4096) {
            return Err(invalid("invalid decompressed VBA chunk size"));
        }
    }
    if output.is_empty() {
        return Err(invalid("empty compressed VBA container"));
    }
    Ok(output)
}
