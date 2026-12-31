//! Several files as one .zip, made while it is sent. Nothing is made smaller, so its size is known
//! before the first byte. Files from 4 GB on, and more than 65,535 of them, use the newer form that
//! is called zip64.

use crate::tree::{Entry, What};

const BIG: u64 = 0xFFFF_FFFF;
/// Names are UTF-8, and the number that checks a file comes behind it.
const FLAGS: u16 = (1 << 11) + (1 << 3);
/// Made by Linux, so that rights and links are kept.
const MADE_BY: u16 = (3 << 8) + 45;

/// One file, folder or link in the .zip.
#[derive(Clone, Debug)]
pub struct Item {
    pub entry: Entry,
    /// With slashes. A folder ends with one.
    pub name: String,
    pub size: u64,
}

fn put16(out: &mut Vec<u8>, n: u16) {
    out.extend(n.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, n: u32) {
    out.extend(n.to_le_bytes());
}

fn put64(out: &mut Vec<u8>, n: u64) {
    out.extend(n.to_le_bytes());
}

/// A time in the old form: the date, and the time in steps of two seconds.
fn dos(seconds: i64) -> (u16, u16) {
    let days = seconds.div_euclid(86400);
    let rest = seconds.rem_euclid(86400);
    // Days to year, month and day, as in Howard Hinnant's `civil_from_days`
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    if !(1980..=2107).contains(&year) {
        return ((1 << 5) + 1, 0);
    }
    let date = ((year - 1980) << 9) + (month << 5) + day;
    let time = ((rest / 3600) << 11) + ((rest / 60 % 60) << 5) + rest % 60 / 2;
    (date as u16, time as u16)
}

impl Item {
    fn is_big(&self) -> bool {
        self.size >= BIG
    }

    fn seconds(&self) -> i64 {
        self.entry.changed.div_euclid(1_000_000_000)
    }

    /// The time as it really is, for programs that know this field.
    fn time(&self, out: &mut Vec<u8>) {
        put16(out, 0x5455);
        put16(out, 5);
        out.push(1);
        let seconds = self.seconds().clamp(i32::MIN.into(), i32::MAX.into());
        out.extend((seconds as i32).to_le_bytes());
    }

    /// The part in front of the content.
    pub fn head(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let (date, time) = dos(self.seconds());
        put32(&mut out, 0x0403_4b50);
        put16(&mut out, 45);
        put16(&mut out, FLAGS);
        put16(&mut out, 0);
        put16(&mut out, time);
        put16(&mut out, date);
        put32(&mut out, 0);
        let size = if self.is_big() { BIG as u32 } else { 0 };
        put32(&mut out, size);
        put32(&mut out, size);
        put16(&mut out, self.name.len() as u16);
        put16(&mut out, if self.is_big() { 29 } else { 9 });
        out.extend(self.name.as_bytes());
        if self.is_big() {
            put16(&mut out, 1);
            put16(&mut out, 16);
            put64(&mut out, 0);
            put64(&mut out, 0);
        }
        self.time(&mut out);
        out
    }

    /// The part behind it. `crc` checks the content.
    pub fn tail(&self, crc: u32) -> Vec<u8> {
        let mut out = Vec::new();
        put32(&mut out, 0x0807_4b50);
        put32(&mut out, crc);
        for _ in 0..2 {
            match self.is_big() {
                true => put64(&mut out, self.size),
                false => put32(&mut out, self.size as u32),
            }
        }
        out
    }

    /// The line in the list at the end. `at` is where the item begins.
    fn line(&self, crc: u32, at: u64) -> Vec<u8> {
        let mut out = Vec::new();
        let (date, time) = dos(self.seconds());
        let small = |n: u64| if n >= BIG { BIG as u32 } else { n as u32 };
        let mut more = Vec::new();
        if self.is_big() {
            put64(&mut more, self.size);
            put64(&mut more, self.size);
        }
        if at >= BIG {
            put64(&mut more, at);
        }
        let kind = match self.entry.what {
            What::File => 0o100_000,
            What::Folder => 0o040_000,
            What::Link(_) => 0o120_000,
        };
        let is_folder = self.entry.what == What::Folder;
        put32(&mut out, 0x0201_4b50);
        put16(&mut out, MADE_BY);
        put16(&mut out, 45);
        put16(&mut out, FLAGS);
        put16(&mut out, 0);
        put16(&mut out, time);
        put16(&mut out, date);
        put32(&mut out, crc);
        put32(&mut out, small(self.size));
        put32(&mut out, small(self.size));
        put16(&mut out, self.name.len() as u16);
        let more_size = if more.is_empty() { 0 } else { more.len() + 4 };
        put16(&mut out, (more_size + 9) as u16);
        put16(&mut out, 0);
        put16(&mut out, 0);
        put16(&mut out, 0);
        put32(
            &mut out,
            ((kind + (self.entry.mode & 0o777)) << 16) + if is_folder { 16 } else { 0 },
        );
        put32(&mut out, small(at));
        out.extend(self.name.as_bytes());
        if !more.is_empty() {
            put16(&mut out, 1);
            put16(&mut out, more.len() as u16);
            out.extend(more);
        }
        self.time(&mut out);
        out
    }

    fn whole(&self) -> u64 {
        (self.head().len() + self.tail(0).len()) as u64 + self.size
    }
}

/// The list at the end. `crcs` are the numbers of the items.
pub fn end(items: &[Item], crcs: &[u32]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    for (n, item) in items.iter().enumerate() {
        out.extend(item.line(crcs.get(n).copied().unwrap_or(0), at));
        at += item.whole();
    }
    let size = out.len() as u64;
    let count = items.len() as u64;
    if count >= 0xFFFF || at >= BIG || size >= BIG {
        let here = at + size;
        put32(&mut out, 0x0606_4b50);
        put64(&mut out, 44);
        put16(&mut out, MADE_BY);
        put16(&mut out, 45);
        put32(&mut out, 0);
        put32(&mut out, 0);
        put64(&mut out, count);
        put64(&mut out, count);
        put64(&mut out, size);
        put64(&mut out, at);
        put32(&mut out, 0x0706_4b50);
        put32(&mut out, 0);
        put64(&mut out, here);
        put32(&mut out, 1);
    }
    put32(&mut out, 0x0605_4b50);
    put32(&mut out, 0);
    let few = count.min(0xFFFF) as u16;
    put16(&mut out, few);
    put16(&mut out, few);
    put32(&mut out, size.min(BIG) as u32);
    put32(&mut out, at.min(BIG) as u32);
    put16(&mut out, 0);
    out
}

/// How long the whole .zip will be.
pub fn size(items: &[Item]) -> u64 {
    items.iter().map(Item::whole).sum::<u64>() + end(items, &[]).len() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_become_the_old_form() {
        // 2026-12-31 17:57:30
        assert_eq!(
            dos(1_798_739_850),
            (46 << 9 | 12 << 5 | 31, 17 << 11 | 57 << 5 | 15)
        );
        assert_eq!(
            dos(951_782_400),
            (20 << 9 | 2 << 5 | 29, 0),
            "29 February 2000"
        );
        assert_eq!(dos(0), (33, 0), "before 1980");
    }

    fn item(name: &str, size: u64) -> Item {
        let entry = Entry {
            of: 0,
            below: String::new(),
            what: What::File,
            size,
            changed: 0,
            mode: 0o644,
        };
        Item {
            entry,
            name: name.into(),
            size,
        }
    }

    #[test]
    fn large_ones_use_the_newer_form() {
        assert_eq!(item("a", BIG - 1).tail(7).len(), 16);
        assert_eq!(item("a", BIG).tail(7).len(), 24);
        assert_eq!(item("a", BIG).head().len(), item("a", 0).head().len() + 20);
        let few = end(&[item("a", 1), item("b", 1)], &[0, 0]);
        assert!(!few.windows(4).any(|w| w == 0x0606_4b50_u32.to_le_bytes()));
        // The second one begins behind 4 GB
        let many = end(&[item("a", BIG), item("b", 1)], &[0, 0]);
        assert!(many.windows(4).any(|w| w == 0x0606_4b50_u32.to_le_bytes()));
        let line = item("b", 1).line(0, BIG + 5);
        assert!(line.windows(8).any(|w| w == (BIG + 5).to_le_bytes()));
    }

    #[test]
    fn it_says_how_it_was_made() {
        let one = item("ü.txt", 5);
        let head = one.head();
        assert_eq!(&head[..4], b"PK\x03\x04");
        // Bit 3 and bit 11
        assert_eq!(head[6..8], [0x08, 0x08]);
        let end = end(&[one], &[7]);
        assert_eq!(&end[..4], b"PK\x01\x02");
        assert_eq!(end[4..6], [45, 3]);
        assert_eq!(end[8..10], [0x08, 0x08]);
    }

    #[test]
    fn every_day_has_its_date() {
        let mut date = (1980, 1, 1);
        for day in 3652..3652 + 128 * 366 {
            let (year, month, of_month) = date;
            let expected = match year <= 2107 {
                true => ((year - 1980) << 9 | month << 5 | of_month, 12 << 11),
                false => (33, 0),
            };
            assert_eq!(dos(day * 86400 + 12 * 3600), expected, "{date:?}");
            let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let long = match month {
                2 => 28 + u16::from(leap),
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            date = match (of_month == long, month) {
                (false, _) => (year, month, of_month + 1),
                (true, 12) => (year + 1, 1, 1),
                (true, _) => (year, month + 1, 1),
            };
        }
    }

    #[test]
    fn a_line_says_all_about_its_item() {
        let mut one = item("a", 5);
        one.entry.changed = 1_798_739_850 * 1_000_000_000;
        let (date, time) = dos(1_798_739_850);
        let n16 = |bytes: &[u8], at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let head = one.head();
        assert_eq!((n16(&head, 10), n16(&head, 12)), (time, date));
        // The real time comes behind the name
        assert_eq!(head[31 + 5..], 1_798_739_850_i32.to_le_bytes());
        let line = one.line(7, 9);
        assert_eq!((n16(&line, 12), n16(&line, 14)), (time, date));
        let n32 = |at: usize| u32::from_le_bytes(line[at..at + 4].try_into().unwrap());
        assert_eq!([16, 20, 24, 42].map(n32), [7, 5, 5, 9]);
        assert_eq!((n16(&line, 28), n16(&line, 30)), (1, 9));
        assert_eq!(n32(38), 0o100_644 << 16);
        assert_eq!(line.len(), 46 + 1 + 9);
        let mut folder = item("a/", 0);
        folder.entry.what = What::Folder;
        folder.entry.mode = 0o2755;
        let of_folder = folder.line(0, 0);
        assert_eq!(
            of_folder[38..42],
            ((0o040_755_u32 << 16) + 16).to_le_bytes()
        );
        // One of 4 GB has its size and its place behind the name
        one.size = BIG;
        let line = one.line(7, BIG);
        assert_eq!(n16(&line, 30), 9 + 4 + 24);
        assert_eq!(line.len(), 46 + 1 + 9 + 4 + 24);
        let both = [item("a", 5), item("b", 6)];
        let whole = size(&both);
        let end = end(&both, &[0, 0]);
        let heads: usize = both.iter().map(|i| i.head().len() + i.tail(0).len()).sum();
        assert_eq!(whole, (heads + 11 + end.len()) as u64);
        // The second one begins where the first ends
        let second = 46 + 1 + 9;
        let at = u32::from_le_bytes(end[second + 42..second + 46].try_into().unwrap());
        assert_eq!(
            at as usize,
            both[0].head().len() + both[0].tail(0).len() + 5
        );
    }
}
