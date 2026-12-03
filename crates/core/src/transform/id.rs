//! UUID / ULID / XID を作る。
//!
//! 時刻と乱数（[`SplitMix64`]）は引数で受け取る純粋関数（Functional Core）。
//! 現在時刻や種の取得は呼び出し側（Imperative Shell）の仕事。

use chrono::{DateTime, Utc};

use super::random::SplitMix64;

/// ULID の Crockford の Base32
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// XID の Base32（base32hex の小文字）
const BASE32_HEX: &[u8; 32] = b"0123456789abcdefghijklmnopqrstuv";

/// UUID v4（すべて乱数）
pub fn uuid_v4(random: &mut SplitMix64) -> String {
    uuid::Builder::from_random_bytes(random_array(random))
        .into_uuid()
        .hyphenated()
        .to_string()
}

/// UUID v7。先頭 48 ビットがミリ秒の時刻（作った順に並ぶ）。
pub fn uuid_v7(now: DateTime<Utc>, random: &mut SplitMix64) -> String {
    // 16 バイト読み、時刻で上書きされない後ろ 10 バイトを使う（v4 と同じ乱数の並びにする）
    let bytes: [u8; 16] = random_array(random);
    let mut tail = [0; 10];
    tail.copy_from_slice(&bytes[6..]);
    uuid::Builder::from_unix_timestamp_millis(unix_millis(now), &tail)
        .into_uuid()
        .hyphenated()
        .to_string()
}

/// ULID。48 ビットのミリ秒 + 80 ビットの乱数を Crockford の Base32 で 26 文字に。
pub fn ulid(now: DateTime<Utc>, random: &mut SplitMix64) -> String {
    let mut bytes = unix_millis(now).to_be_bytes()[2..].to_vec();
    bytes.extend(random.bytes(10));
    // 128 ビットを 130 ビットにするため、先頭に 0 を 2 ビット足す
    base32(&bytes, CROCKFORD, 2)
}

/// <https://github.com/rs/xid>: 4 バイトの秒 + 3 バイトのマシン + 2 バイトのプロセス + 3 バイトのカウンタ。
///
/// マシンとプロセスは乱数で決める。同じ秒の中ではカウンタの順に並ぶ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XidGenerator {
    machine: [u8; 3],
    process: [u8; 2],
    counter: u32,
}

impl XidGenerator {
    #[must_use]
    pub fn new(random: &mut SplitMix64) -> Self {
        let machine = random_array(random);
        let process = random_array(random);
        let counter = random.next_u24();
        Self {
            machine,
            process,
            counter,
        }
    }

    pub fn next(&mut self, now: DateTime<Utc>) -> String {
        let seconds = u32::try_from(now.timestamp().max(0)).unwrap_or(u32::MAX);
        let mut bytes = seconds.to_be_bytes().to_vec();
        bytes.extend(self.machine);
        bytes.extend(self.process);
        bytes.extend(&self.counter.to_be_bytes()[1..]);
        self.counter = (self.counter + 1) & 0xFF_FFFF;
        // 96 ビットを 100 ビットにするため、末尾に 0 を 4 ビット足す
        base32(&bytes, BASE32_HEX, 0)
    }
}

/// 1970 年からのミリ秒。それより前は 0。
fn unix_millis(now: DateTime<Utc>) -> u64 {
    u64::try_from(now.timestamp_millis()).unwrap_or(0)
}

fn random_array<const N: usize>(random: &mut SplitMix64) -> [u8; N] {
    std::array::from_fn(|_| random.next_byte())
}

/// 先頭に `leading_zero_bits` 個の 0 を足し、上位ビットから 5 ビットずつ読む。足りない末尾は 0 で埋める。
pub(crate) fn base32(bytes: &[u8], alphabet: &[u8; 32], leading_zero_bits: usize) -> String {
    let total = leading_zero_bits + bytes.len() * 8;
    let bit = |index: usize| -> usize {
        index
            .checked_sub(leading_zero_bits)
            .and_then(|index| {
                bytes
                    .get(index / 8)
                    .map(|byte| (byte >> (7 - index % 8)) & 1)
            })
            .map_or(0, usize::from)
    };
    (0..total.div_ceil(5))
        .map(|group| {
            let value = (0..5).fold(0, |value, offset| value << 1 | bit(group * 5 + offset));
            char::from(alphabet[value])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn at(seconds: i64, millis: u32) -> DateTime<Utc> {
        DateTime::from_timestamp(seconds, millis * 1_000_000).unwrap()
    }

    #[test]
    fn ulidは仕様の例の時刻で始まる() {
        let mut random = SplitMix64::new(1);
        let value = ulid(at(1_469_918_176, 385), &mut random);
        assert_eq!(value.len(), 26);
        assert!(value.starts_with("01ARYZ6S41"), "{value}");
    }

    #[test]
    fn xidのbase32はrs_xidの例と同じ() {
        let bytes = [
            0x4D, 0x88, 0xE1, 0x5B, 0x60, 0xF4, 0x86, 0xE4, 0x28, 0x41, 0x2D, 0xC9,
        ];
        assert_eq!(base32(&bytes, BASE32_HEX, 0), "9m4e2mr0ui3e8a215n4g");
    }

    /// 同じ種・同じ時刻からは、いつも同じ値になる
    #[test]
    fn 同じ種と時刻なら同じ値() {
        let now = at(1_764_720_000, 0);
        let mut random = SplitMix64::new(42);
        assert_eq!(uuid_v4(&mut random), "95035294-f206-4da4-95ae-bfbee6b7dcf2");
        assert_eq!(uuid_v4(&mut random), "751d0760-e899-4591-9011-351f0743755e");
        assert_eq!(
            uuid_v7(now, &mut SplitMix64::new(42)),
            "019ae182-3c00-7da4-95ae-bfbee6b7dcf2"
        );
        assert_eq!(
            ulid(now, &mut SplitMix64::new(42)),
            "01KBGR4F00JM1N557J0SET9NDE"
        );
        let mut xid = XidGenerator::new(&mut SplitMix64::new(42));
        assert_eq!(
            [xid.next(now), xid.next(now), xid.next(now)],
            [
                "d4nnr04l0d999shsg3dg",
                "d4nnr04l0d999shsg3e0",
                "d4nnr04l0d999shsg3eg"
            ]
        );
    }

    #[test]
    fn 一九七〇年より前は0として扱う() {
        let before = at(-10, 0);
        assert!(uuid_v7(before, &mut SplitMix64::new(1)).starts_with("00000000-0000-7"));
        assert!(ulid(before, &mut SplitMix64::new(1)).starts_with("0000000000"));
        assert!(
            XidGenerator::new(&mut SplitMix64::new(1))
                .next(before)
                .starts_with("000000")
        );
    }

    /// 2000 年から 2100 年までのミリ秒
    fn millis() -> impl Strategy<Value = i64> {
        946_684_800_000i64..4_102_444_800_000
    }

    fn from_millis(millis: i64) -> DateTime<Utc> {
        DateTime::from_timestamp_millis(millis).unwrap()
    }

    proptest! {
        /// 時刻が先なら、乱数に関係なく文字列として前に並ぶ
        #[test]
        fn ulidとuuid_v7とxidは時刻順に並ぶ(
            a in millis(), b in millis(), seed_a: u64, seed_b: u64
        ) {
            let (earlier, later) = (from_millis(a.min(b)), from_millis(a.max(b)));
            prop_assume!(earlier < later);
            let (mut ra, mut rb) = (SplitMix64::new(seed_a), SplitMix64::new(seed_b));
            prop_assert!(ulid(earlier, &mut ra) < ulid(later, &mut rb));
            prop_assert!(uuid_v7(earlier, &mut ra) < uuid_v7(later, &mut rb));
            if earlier.timestamp() < later.timestamp() {
                prop_assert!(
                    XidGenerator::new(&mut ra).next(earlier) < XidGenerator::new(&mut rb).next(later)
                );
            }
        }

        #[test]
        fn idの形(now in millis(), seed: u64) {
            let now = from_millis(now);
            let mut random = SplitMix64::new(seed);
            let v4 = uuid::Uuid::parse_str(&uuid_v4(&mut random)).unwrap();
            prop_assert_eq!(v4.get_version_num(), 4);
            let v7 = uuid::Uuid::parse_str(&uuid_v7(now, &mut random)).unwrap();
            prop_assert_eq!(v7.get_version_num(), 7);
            let ulid = ulid(now, &mut random);
            prop_assert_eq!(ulid.len(), 26);
            prop_assert!(ulid.bytes().all(|b| CROCKFORD.contains(&b)));
            let xid = XidGenerator::new(&mut random).next(now);
            prop_assert_eq!(xid.len(), 20);
            prop_assert!(xid.bytes().all(|b| BASE32_HEX.contains(&b)));
        }
    }
}
