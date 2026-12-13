//! 性能を測るシナリオの入力（大きいファイル）を、決まった種から作る。
//!
//! 大きいファイルはリポジトリに置かない。シナリオは入力を名前で指し（`source = "gen/log-10m.txt"`）、名前がそのまま
//! 作り方（大きさ）になる。乱数の種は名前から決まるので、同じ名前なら、いつどの機械で作っても同じバイト列になる。
//!
//! 名前は `log-<大きさ>.txt` で、中身は短い行のログのようなテキスト（日本語まじり。ときどき空の行と字下げした行）。
//!
//! 大きさは `256k`・`10m` のように書く（`k` は 1024 倍、`m` は 1024 × 1024 倍）。**`500k` と `1m` の 2 つだけは
//! 10 進の 500,000 バイト・1,000,000 バイト**（1 MiB の境目の手前を指すため）。ちょうど 1 MiB は `1024k` と書く。
//! 1 つの大きさの書き方は 1 つだけにする（`2048k` は読まない。`2m` と書く）。名前が違えば種が違ってしまうので。
//!
//! できるファイルは**ちょうどその大きさ**になる（終わりの詰め物の行で合わせる）。改行で終わる。
//!
//! 中身は、どこにでもある買い物の品名・店・地名を並べた作り話。作り方を変えたら [`GEN_VERSION`] を上げる
//! （前の版の入力で取った時間とは比べられなくなる）。上げ忘れは、固定のハッシュと比べるテストが落ちて分かる。

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read as _, Write};
use std::path::{Path, PathBuf};

/// 入力の作り方の版。作るバイト列が 1 つでも変わるなら上げる
pub const GEN_VERSION: u32 = 1;

/// シナリオの `source` のうち、ここで作る入力を指すものの頭
pub const SOURCE_PREFIX: &str = "gen/";

/// 名前の頭と終わり。大きさはそのあいだに書く
const PREFIX: &str = "log-";
const SUFFIX: &str = ".txt";

const KIB: u64 = 1024;
const MIB: u64 = 1024 * 1024;

/// いちばん小さい大きさ
const MIN_BYTES: u64 = KIB;

/// いちばん大きい大きさ（名前の書き間違いでディスクを埋めないため）
const MAX_BYTES: u64 = 1024 * MIB;

/// 終わりの詰め物の行の長さ（改行を含むバイト数）
const PAD_WIDTH: u64 = 80;

/// 作る入力の 1 つ（大きさ）。名前と 1 対 1
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenSpec {
    bytes: u64,
}

impl GenSpec {
    /// 名前（`log-10m.txt`）を読む。知らない形・読めない大きさは失敗
    pub fn parse(name: &str) -> Result<Self, String> {
        let size = name
            .strip_prefix(PREFIX)
            .and_then(|rest| rest.strip_suffix(SUFFIX))
            .ok_or_else(|| {
                format!("unknown generated input {name:?} (expected e.g. log-10m.txt)")
            })?;
        let spec = Self {
            bytes: parse_size(size)
                .map_err(|error| format!("generated input {name:?}: {error}"))?,
        };
        // 1 つの大きさの書き方を 1 つにする（`2048k` と `2m` で種が分かれないように）
        if spec.name() == name {
            Ok(spec)
        } else {
            Err(format!(
                "generated input {name:?}: write it as {:?}",
                spec.name()
            ))
        }
    }

    /// シナリオの `source` を読む。[`SOURCE_PREFIX`] で始まらなければ、ここで作る入力ではない（`None`）
    pub fn from_source(source: &str) -> Option<Result<Self, String>> {
        source.strip_prefix(SOURCE_PREFIX).map(Self::parse)
    }

    /// 名前（[`GenSpec::parse`] で読むと元に戻る）
    pub fn name(self) -> String {
        format!("{PREFIX}{}{SUFFIX}", size_label(self.bytes))
    }

    /// できるファイルの大きさ（バイト。ちょうど）
    const fn bytes(self) -> u64 {
        self.bytes
    }

    /// 中身を `out` に書き、書いた全体の FNV-1a（64 ビット）を返す。`out` は自分でまとめて書くもの
    /// （`BufWriter`・`Vec<u8>`）を渡す
    fn write_to<W: Write>(self, out: W) -> io::Result<u64> {
        let mut sink = Sink {
            out,
            hash: Fnv1a::new(),
            written: 0,
        };
        let mut rng = Rng::new(fnv1a(self.name().as_bytes()));
        let mut clock = 0;
        let mut text = String::new();
        // 行を入るだけ並べ、残りを詰め物の行で埋める
        loop {
            text.clear();
            log_line(&mut rng, &mut clock, &mut text);
            if sink.written + len(&text) + 1 > self.bytes {
                break;
            }
            sink.put(text.as_bytes())?;
        }
        // 残りは 1 以上。終わりの 1 行が空にならないように切る
        let mut left = self.bytes.saturating_sub(sink.written);
        while left > 0 {
            let line = if left < PAD_WIDTH + 1 {
                left
            } else {
                PAD_WIDTH
            };
            let body = usize::try_from(line - 1).unwrap_or(0);
            sink.put("-".repeat(body).as_bytes())?;
            sink.put(b"\n")?;
            left -= line;
        }
        sink.out.flush()?;
        if sink.written == self.bytes {
            Ok(sink.hash.finish())
        } else {
            Err(io::Error::other(format!(
                "{}: wrote {} bytes, expected {}",
                self.name(),
                sink.written,
                self.bytes
            )))
        }
    }
}

/// 大きさの書き方（`256k`・`10m`）をバイト数にする。`500k` と `1m` だけは 10 進
fn parse_size(text: &str) -> Result<u64, String> {
    let bad = || format!("bad size {text:?} (expected e.g. 256k, 500k, 1m, 10m)");
    let bytes = match text {
        "500k" => 500_000,
        "1m" => 1_000_000,
        _ => {
            let (digits, unit) = text
                .split_at_checked(text.len().saturating_sub(1))
                .ok_or_else(bad)?;
            let unit = match unit {
                "k" => KIB,
                "m" => MIB,
                _ => return Err(bad()),
            };
            if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(bad());
            }
            digits
                .parse::<u64>()
                .ok()
                .and_then(|count| count.checked_mul(unit))
                .ok_or_else(bad)?
        }
    };
    if (MIN_BYTES..=MAX_BYTES).contains(&bytes) {
        Ok(bytes)
    } else {
        Err(format!("size {text:?} is out of range (1k to 1024m)"))
    }
}

/// バイト数を、大きさの書き方に戻す（[`parse_size`] の逆）
fn size_label(bytes: u64) -> String {
    match bytes {
        500_000 => "500k".to_string(),
        1_000_000 => "1m".to_string(),
        // ちょうど 1 MiB は `1m`（10 進）とぶつかるので `1024k`
        _ if bytes.is_multiple_of(MIB) && bytes != MIB => format!("{}m", bytes / MIB),
        _ => format!("{}k", bytes / KIB),
    }
}

fn len(text: &str) -> u64 {
    len_of(text.len())
}

fn len_of(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

/// 入力の置き場の根（`<target>/perf/v<版>`）。この下の `gen/<名前>` に作るので、シナリオの `source` を探すフォルダと
/// してそのまま渡せる。版ごとに分けるので、作り方を変えても古いファイルを取り違えない
pub fn root_dir(target: &Path) -> PathBuf {
    target.join("perf").join(format!("v{GEN_VERSION}"))
}

/// 用意できた入力
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    /// ファイルの場所
    pub path: PathBuf,
    /// 前に作ったものをそのまま使ったか
    pub reused: bool,
}

/// `root` の下の `gen/<名前>` に入力を用意する。前に作ったものが残っていて中身が確かなら、作り直さない。
///
/// 作ったときの FNV-1a を隣の `<名前>.fnv` に書いておき、次からは、大きさが合い、ファイルを読み直した FNV-1a が
/// それと合えば使い回す（途中で切れた・書き換わったファイルを測らないため）。作るときは別の名前に書いてから
/// 名前を替えるので、途中で止まっても半端なファイルは残らない
pub fn ensure(root: &Path, spec: GenSpec) -> Result<Input, String> {
    let name = spec.name();
    let folder = root.join(SOURCE_PREFIX.trim_end_matches('/'));
    let path = folder.join(&name);
    let note = folder.join(format!("{name}.fnv"));
    if kept(&path, &note, spec.bytes()) {
        return Ok(Input { path, reused: true });
    }
    let failed = |path: &Path| {
        let shown = path.display().to_string();
        move |error: io::Error| format!("{shown}: {error}")
    };
    fs::create_dir_all(&folder).map_err(failed(&folder))?;
    // 中身と合わない控えを先に消す（作り直しの途中で止まっても、古い控えで通らないように）
    match fs::remove_file(&note) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(failed(&note)(error)),
        _ => {}
    }
    let partial = folder.join(format!("{name}.partial"));
    let file = File::create(&partial).map_err(failed(&partial))?;
    let fnv = spec
        .write_to(BufWriter::new(file))
        .map_err(failed(&partial))?;
    fs::rename(&partial, &path).map_err(failed(&path))?;
    fs::write(&note, format!("{fnv:016x}\n")).map_err(failed(&note))?;
    Ok(Input {
        path,
        reused: false,
    })
}

/// 前に作ったファイルが確かか（あって、大きさと中身が控えと合う）
fn kept(path: &Path, note: &Path, bytes: u64) -> bool {
    let check = || -> Option<bool> {
        if fs::metadata(path).ok()?.len() != bytes {
            return None;
        }
        let noted = u64::from_str_radix(fs::read_to_string(note).ok()?.trim_end(), 16).ok()?;
        let mut file = File::open(path).ok()?;
        let mut hash = Fnv1a::new();
        let mut chunk = vec![0; 1 << 16];
        loop {
            let read = file.read(&mut chunk).ok()?;
            if read == 0 {
                break;
            }
            hash.update(chunk.get(..read)?);
        }
        Some(hash.finish() == noted)
    };
    check().unwrap_or(false)
}

/// FNV-1a（64 ビット）を少しずつ計算する
#[derive(Debug)]
struct Fnv1a(u64);

impl Fnv1a {
    /// 何も読んでいない状態
    const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    /// `bytes` を続きとして読む
    fn update(&mut self, bytes: &[u8]) {
        let mut hash = self.0;
        for &byte in bytes {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 = hash;
    }

    /// ここまでの値
    const fn finish(&self) -> u64 {
        self.0
    }
}

/// `bytes` の FNV-1a（64 ビット）
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = Fnv1a::new();
    hash.update(bytes);
    hash.finish()
}

/// 書きながら、バイト数と FNV-1a を数える
struct Sink<W: Write> {
    out: W,
    hash: Fnv1a,
    written: u64,
}

impl<W: Write> Sink<W> {
    fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.out.write_all(bytes)?;
        self.hash.update(bytes);
        self.written += len_of(bytes.len());
        Ok(())
    }
}

/// 乱数（xorshift64*）。標準ライブラリに乱数がなく、依存も足さないので自前。種が同じなら列も同じ
struct Rng(u64);

impl Rng {
    /// 種は 0 にできない（0 のままになる）ので、0 は別の決まった値に替える
    const fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9e37_79b9_7f4a_7c15
        } else {
            seed
        })
    }

    fn next_u64(&mut self) -> u64 {
        let mut state = self.0;
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        self.0 = state;
        state.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// 0 以上 `bound` 未満（掛けて上の 64 ビットを取る。剰余より偏りが小さい）
    fn below(&mut self, bound: u64) -> u64 {
        let wide = u128::from(self.next_u64()) * u128::from(bound);
        u64::try_from(wide >> 64).unwrap_or(0)
    }

    /// `low` 以上 `high` 未満
    fn range(&mut self, low: u64, high: u64) -> u64 {
        low + self.below(high - low)
    }

    /// 一覧から 1 つ
    fn pick(&mut self, items: &[&'static str]) -> &'static str {
        let index = usize::try_from(self.below(len_of(items.len()))).unwrap_or(0);
        items.get(index).copied().unwrap_or("")
    }
}

/// `String` に書式つきで足す（`String` への書き込みは失敗しない）
macro_rules! put {
    ($out:expr, $($format:tt)*) => {
        let _ = write!($out, $($format)*);
    };
}

// 語の一覧。当たり障りのないものだけ
const PAYMENTS: [&str; 5] = ["CARD", "CASH", "QR", "INVOICE", "BANK"];
const LEVELS: [&str; 7] = [
    "INFO ", "INFO ", "INFO ", "DEBUG", "DEBUG", "WARN ", "ERROR",
];

/// ログのような 1 行（ときどき空の行・字下げした行）。`clock` は行ごとに少しずつ進む秒
fn log_line(rng: &mut Rng, clock: &mut u64, out: &mut String) {
    *clock += rng.below(3);
    let roll = rng.below(100);
    if roll < 3 {
        out.push('\n');
        return;
    }
    if roll < 6 {
        let line = rng.range(10, 900);
        put!(out, "    at orders::service::handle (service.rs:{line})\n");
        return;
    }
    log_head(rng, *clock, out);
    let (first, second, third) = (rng.below(10_000_000), rng.below(100_000), rng.below(1000));
    match rng.below(7) {
        0 => {
            put!(
                out,
                "注文を受け付けました order=ORD-{first:07} user=u{second:05} elapsed={third}ms"
            );
        }
        1 => {
            put!(
                out,
                "在庫を引き当てました sku=P-{second:05} qty={third} shelf=S{}",
                first % 40
            );
        }
        2 => {
            put!(
                out,
                "支払いが済みました method={} amount={second} txn={first:08x}",
                rng.pick(&PAYMENTS)
            );
        }
        3 => {
            put!(
                out,
                "request GET /api/v1/orders/{first} status=200 bytes={second}"
            );
        }
        4 => {
            put!(
                out,
                "接続が時間切れになりました (timeout) host=db{}.example retry={}",
                third % 8,
                second % 5
            );
        }
        5 => {
            put!(out, "cache miss key=order:{first} ttl={third}s");
        }
        _ => {
            put!(
                out,
                "まとめ処理を始めます job=nightly-{third} items={second}"
            );
        }
    }
    out.push('\n');
}

/// ログの行の頭（日時・重さ・担当）
fn log_head(rng: &mut Rng, clock: u64, out: &mut String) {
    put!(
        out,
        "2031-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {} [worker-{}] ",
        clock / 2_419_200 % 12 + 1,
        clock / 86_400 % 28 + 1,
        clock / 3600 % 24,
        clock / 60 % 60,
        clock % 60,
        rng.below(1000),
        rng.pick(&LEVELS),
        rng.below(16)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 名前から作った中身
    fn made(name: &str) -> Vec<u8> {
        let spec = GenSpec::parse(name).unwrap();
        let mut bytes = Vec::new();
        let fnv = spec.write_to(&mut bytes).unwrap();
        assert_eq!(fnv, fnv1a(&bytes), "{name}");
        assert_eq!(len_of(bytes.len()), spec.bytes(), "{name}");
        bytes
    }

    /// 名前から作った中身（UTF-8 として妥当）
    fn text(name: &str) -> String {
        String::from_utf8(made(name)).unwrap()
    }

    #[test]
    fn fnv1a_matches_the_published_vectors() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
        let mut hash = Fnv1a::new();
        hash.update(b"foo");
        hash.update(b"bar");
        assert_eq!(hash.finish(), fnv1a(b"foobar"));
    }

    #[test]
    fn rng_is_fixed_by_the_seed_and_stays_in_range() {
        let (mut first, mut second, mut other) = (Rng::new(7), Rng::new(7), Rng::new(8));
        let draws = |rng: &mut Rng| (0..8).map(|_| rng.next_u64()).collect::<Vec<_>>();
        let expected = draws(&mut first);
        assert_eq!(expected, draws(&mut second));
        assert_ne!(expected, draws(&mut other));
        // 種 0 でも止まらない
        assert_ne!(Rng::new(0).next_u64(), 0);
        let mut seen = [false; 5];
        for _ in 0..200 {
            let value = first.range(3, 8);
            assert!((3..8).contains(&value));
            seen[usize::try_from(value - 3).unwrap()] = true;
        }
        assert_eq!(seen, [true; 5]);
    }

    #[test]
    fn parses_names() {
        let cases = [
            ("log-10m.txt", 10 * MIB),
            ("log-100m.txt", 100 * MIB),
            ("log-256k.txt", 256 * KIB),
            ("log-500k.txt", 500_000),
            ("log-1m.txt", 1_000_000),
            ("log-1024k.txt", MIB),
            ("log-1k.txt", KIB),
            ("log-1024m.txt", 1024 * MIB),
        ];
        for (name, bytes) in cases {
            let spec = GenSpec::parse(name).unwrap();
            assert_eq!(spec.bytes(), bytes, "{name}");
            assert_eq!(spec.name(), name);
        }
    }

    #[test]
    fn rejects_unknown_names() {
        let cases = [
            "",
            "log.txt",
            "log-.txt",
            "log-10.txt",
            "log-10g.txt",
            "log-m.txt",
            "log-10M.txt",
            "log-+10m.txt",
            "log-１m.txt",
            "log-10m.md",
            "md-10m.md",
            "gen/log-10m.txt",
            "log-10m.txt ",
            // 小さすぎ・大きすぎ・あふれ
            "log-0k.txt",
            "log-1025m.txt",
            "log-99999999999999999999m.txt",
            // 書き方は 1 つだけ
            "log-2048k.txt",
            "log-010m.txt",
        ];
        for name in cases {
            assert!(GenSpec::parse(name).is_err(), "{name:?}");
        }
        let hint = GenSpec::parse("log-2048k.txt").unwrap_err();
        assert!(hint.contains("log-2m.txt"), "{hint}");
    }

    #[test]
    fn reads_scene_sources() {
        assert_eq!(GenSpec::from_source("big.txt"), None);
        assert_eq!(
            GenSpec::from_source("gen/log-10m.txt"),
            Some(GenSpec::parse("log-10m.txt"))
        );
        assert!(GenSpec::from_source("gen/nothing.txt").unwrap().is_err());
    }

    /// 同じ名前なら、何度作っても同じ。大きさ（= 名前 = 種）が違えば、頭の 4 KiB のうちにもう違う
    /// （小さいほうの頭を切り出したものにはならない）
    #[test]
    fn same_name_same_bytes() {
        let small = made("log-8k.txt");
        assert_eq!(made("log-8k.txt"), small);
        assert_ne!(small[..4096], made("log-9k.txt")[..4096]);
    }

    /// どの大きさでも、ちょうどその大きさになる（終わりの詰め物の境目を 1 KiB 刻みで通す）
    #[test]
    fn exact_size_at_every_boundary() {
        for kib in 1..=24 {
            assert_eq!(len(&text(&format!("log-{kib}k.txt"))), kib * KIB, "{kib}k");
        }
        assert_eq!(made("log-500k.txt").len(), 500_000);
    }

    /// 作り方を変えたのに [`GEN_VERSION`] を上げ忘れると、ここが落ちる（値を直すときは版も上げる）
    #[test]
    fn bytes_are_pinned_to_the_version() {
        assert_eq!(GEN_VERSION, 1);
        let now = fnv1a(&made("log-64k.txt"));
        assert_eq!(now, 0xd00f_c6b5_1534_91fd, "{now:#018x}");
    }

    #[test]
    fn log_has_short_lines() {
        let text = text("log-64k.txt");
        assert!(text.ends_with('\n') && !text.contains('\r'));
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.len() > 400, "{}", lines.len());
        assert!(lines.iter().all(|line| line.len() <= 160));
        let dated = lines
            .iter()
            .filter(|line| line.starts_with("2031-"))
            .count();
        assert!(dated * 10 > lines.len() * 8, "{dated} of {}", lines.len());
        assert!(lines.iter().any(|line| line.is_empty()));
        assert!(lines.iter().any(|line| line.starts_with("    at ")));
        assert!(lines.iter().any(|line| !line.is_ascii()));
        // シナリオがキーで打って探せる、英数の語
        assert!(text.contains("timeout") && text.contains("order=ORD-"));
    }

    /// 前に作ったものは使い回し、中身・控え・大きさが合わなければ作り直す
    #[test]
    fn ensure_reuses_only_intact_files() {
        let base = std::env::temp_dir().join(format!("zz-xtask-perf-input-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let root = root_dir(&base);
        assert_eq!(root, base.join("perf/v1"));
        let spec = GenSpec::parse("log-4k.txt").unwrap();
        let expected = made("log-4k.txt");

        let first = ensure(&root, spec).unwrap();
        assert_eq!(first.path, root.join("gen/log-4k.txt"));
        assert!(!first.reused);
        assert_eq!(fs::read(&first.path).unwrap(), expected);
        assert_eq!(
            fs::read_to_string(root.join("gen/log-4k.txt.fnv")).unwrap(),
            format!("{:016x}\n", fnv1a(&expected))
        );
        assert!(!root.join("gen/log-4k.txt.partial").exists());

        let again = ensure(&root, spec).unwrap();
        assert!(again.reused);
        assert_eq!(again.path, first.path);

        // 大きさは同じで中身が違う
        let mut broken = expected.clone();
        broken[100] ^= 1;
        fs::write(&first.path, &broken).unwrap();
        assert_eq!(ensure(&root, spec).unwrap(), first);
        assert_eq!(fs::read(&first.path).unwrap(), expected);

        // 途中で切れた
        fs::write(&first.path, &expected[..1000]).unwrap();
        assert_eq!(ensure(&root, spec).unwrap(), first);

        // 控えがない・読めない
        fs::remove_file(root.join("gen/log-4k.txt.fnv")).unwrap();
        assert_eq!(ensure(&root, spec).unwrap(), first);
        fs::write(root.join("gen/log-4k.txt.fnv"), "?\n").unwrap();
        assert_eq!(ensure(&root, spec).unwrap(), first);
        assert!(ensure(&root, spec).unwrap().reused);

        fs::remove_dir_all(&base).unwrap();
    }
}
