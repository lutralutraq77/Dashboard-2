//! Bytes as text, for the pieces of files that go through JSON.

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode(bytes: &[u8]) -> String {
    let mut text = Vec::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let get = |at: usize| u32::from(three.get(at).copied().unwrap_or(0));
        let value = get(0) << 16 | get(1) << 8 | get(2);
        for n in 0..4 {
            text.push(match n <= three.len() {
                true => LETTERS[(value >> (18 - 6 * n) & 63) as usize],
                false => b'=',
            });
        }
    }
    String::from_utf8(text).unwrap_or_default()
}

const fn numbers() -> [u8; 256] {
    let mut all = [255; 256];
    let mut n = 0;
    while n < 64 {
        all[LETTERS[n] as usize] = n as u8;
        n += 1;
    }
    all
}

/// Nothing, if it is not base64.
pub fn decode(text: &str) -> Option<Vec<u8>> {
    const NUMBERS: [u8; 256] = numbers();
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let short = text.bytes().rev().take(2).filter(|b| *b == b'=').count();
    let letters = &text.as_bytes()[..text.len() - short];
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    for four in letters.chunks(4) {
        let mut value = 0;
        for n in 0..4 {
            let number = four.get(n).map_or(0, |letter| NUMBERS[*letter as usize]);
            if number > 63 {
                return None;
            }
            value = value << 6 | u32::from(number);
        }
        bytes.extend(&value.to_be_bytes()[1..four.len()]);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_go_through_and_come_back() {
        assert_eq!(encode(b""), "");
        assert_eq!(encode(b"f"), "Zg==");
        assert_eq!(encode(b"fo"), "Zm8=");
        assert_eq!(encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(encode(&[0xfb, 0xff, 0xfe]), "+//+");
        let all: Vec<u8> = (0..=255).collect();
        for n in [0, 1, 2, 3, 254, 255, 256] {
            assert_eq!(decode(&encode(&all[..n])).unwrap(), &all[..n]);
        }
        for bad in ["Z", "Zg=", "Zg-=", "Z===", "====", "Zg==Zg=="] {
            assert_eq!(decode(bad), None, "{bad}");
        }
    }
}
