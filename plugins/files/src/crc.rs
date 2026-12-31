//! The check number of a file, as archives use it. It shows whether a copy is the same.

const TABLES: [[u32; 256]; 8] = tables();

const fn tables() -> [[u32; 256]; 8] {
    let mut all = [[0; 256]; 8];
    let mut n = 0;
    while n < 256 {
        let mut value = n as u32;
        let mut bit = 0;
        while bit < 8 {
            let more = if value & 1 == 1 { 0xEDB8_8320 } else { 0 };
            value = (value >> 1) ^ more;
            bit += 1;
        }
        all[0][n] = value;
        n += 1;
    }
    let mut table = 1;
    while table < 8 {
        let mut n = 0;
        while n < 256 {
            let before = all[table - 1][n];
            all[table][n] = (before >> 8) ^ all[0][(before & 0xFF) as usize];
            n += 1;
        }
        table += 1;
    }
    all
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Crc(u32);

impl Crc {
    pub fn add(&mut self, bytes: &[u8]) {
        let mut value = !self.0;
        let (eights, rest) = bytes.as_chunks::<8>();
        for eight in eights {
            let one = value ^ u32::from_le_bytes([eight[0], eight[1], eight[2], eight[3]]);
            let two = u32::from_le_bytes([eight[4], eight[5], eight[6], eight[7]]);
            let look = |table: usize, value: u32, at: u32| {
                TABLES[table][(value >> (8 * at) & 0xFF) as usize]
            };
            value = look(7, one, 0) ^ look(6, one, 1) ^ look(5, one, 2) ^ look(4, one, 3);
            value ^= look(3, two, 0) ^ look(2, two, 1) ^ look(1, two, 2) ^ look(0, two, 3);
        }
        for byte in rest {
            value = (value >> 8) ^ TABLES[0][((value ^ u32::from(*byte)) & 0xFF) as usize];
        }
        self.0 = !value;
    }

    pub fn number(self) -> u32 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_the_number_that_everyone_uses() {
        let of = |parts: &[&[u8]]| {
            let mut crc = Crc::default();
            parts.iter().for_each(|part| crc.add(part));
            crc.number()
        };
        assert_eq!(of(&[]), 0);
        assert_eq!(of(&[b"123456789"]), 0xCBF4_3926);
        let words = b"The quick brown fox jumps over the lazy dog";
        assert_eq!(of(&[words]), 0x414F_A339);
        assert_eq!(of(&[&words[..3], &words[3..20], &words[20..]]), 0x414F_A339);
    }
}
