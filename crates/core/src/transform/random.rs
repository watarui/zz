//! 種から決まる乱数（テストで結果を固定するため）。SplitMix64。
//!
//! 値の取り出し方は下の各メソッドのとおりに固定し、同じ種なら同じ ID になる。

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 1 バイト。64 ビットの下位 8 ビット。
    pub fn next_byte(&mut self) -> u8 {
        self.next_u64().to_le_bytes()[0]
    }

    /// `count` バイト
    pub fn bytes(&mut self, count: usize) -> Vec<u8> {
        (0..count).map(|_| self.next_byte()).collect()
    }

    /// 0 以上 2^24 未満。
    /// 64 ビットの下位 32 ビットを 8 ビット右にずらしたもの（2 の累乗の範囲なので棄却は起きない）。
    pub fn next_u24(&mut self) -> u32 {
        let low = self.next_u64() & 0xFFFF_FFFF;
        // 下位 32 ビットを 8 ビットずらしたので 24 ビットに収まる
        u32::try_from(low >> 8).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 同じ種なら同じ並び() {
        let mut a = SplitMix64::new(42);
        let mut b = SplitMix64::new(42);
        assert_eq!(a.bytes(8), b.bytes(8));
        assert_ne!(SplitMix64::new(1).next_u64(), SplitMix64::new(2).next_u64());
    }

    #[test]
    fn 二十四ビットに収まる() {
        let mut random = SplitMix64::new(7);
        assert!((0..1000).all(|_| random.next_u24() < (1 << 24)));
    }
}
