//! 性能を測る場面の入力（大きいファイル）を、決まった種から作る。
//!
//! 大きいファイルはリポジトリに置かない。場面は入力を名前で指し（`source = "gen/log-10m.txt"`）、名前がそのまま
//! 作り方（種類と大きさ）になる。乱数の種は名前から決まるので、同じ名前なら、いつどの機械で作っても同じバイト列になる。
//!
//! | 名前 | 中身 |
//! | --- | --- |
//! | `log-<大きさ>.txt` | 短い行のログのようなテキスト（日本語まじり。ときどき空の行と字下げした行） |
//! | `line-ascii-<大きさ>.json` | 改行のない 1 行の JSON（英数だけ） |
//! | `line-ja-<大きさ>.json` | 同じ形で、品名と備考が日本語 |
//! | `md-<大きさ>.md` | Markdown（見出し・段落・箇条書き・表・コードブロック・引用） |
//! | `rust-<大きさ>.rs` | Rust のコード（構造体・`impl`・関数・定数・列挙・テスト） |
//! | `csv-<大きさ>.csv` | 注文の CSV（12 列。備考にときどきクォート） |
//! | `diff-<大きさ>-old.txt`・`diff-<大きさ>-new.txt` | ログのようなテキストの対（[`DIFF_EVERY`] 行ごとに 1 行だけ違う） |
//!
//! 大きさは `256k`・`10m` のように書く（`k` は 1024 倍、`m` は 1024 × 1024 倍）。**`500k` と `1m` の 2 つだけは
//! 10 進の 500,000 バイト・1,000,000 バイト**（1 MiB の境目の手前を指すため）。ちょうど 1 MiB は `1024k` と書く。
//! 1 つの大きさの書き方は 1 つだけにする（`2048k` は読まない。`2m` と書く）。名前が違えば種が違ってしまうので。
//!
//! どの種類も、できるファイルは**ちょうどその大きさ**になる。1 行の JSON は詰め物の項目で、行のあるものは終わりの
//! 詰め物の行で合わせる。行のあるものは改行で終わる。
//!
//! 中身は、どこにでもある買い物の品名・店・地名を並べた作り話。作り方を変えたら [`GEN_VERSION`] を上げる
//! （前の版の入力で取った時間とは比べられなくなる）。上げ忘れは、固定のハッシュと比べるテストが落ちて分かる。

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read as _, Write};
use std::path::{Path, PathBuf};

/// 入力の作り方の版。作るバイト列が 1 つでも変わるなら上げる
pub const GEN_VERSION: u32 = 1;

/// 場面の `source` のうち、ここで作る入力を指すものの頭
pub const SOURCE_PREFIX: &str = "gen/";

/// 差分の対で、何行ごとに 1 行を違えるか
pub const DIFF_EVERY: u64 = 40;

const KIB: u64 = 1024;
const MIB: u64 = 1024 * 1024;

/// いちばん小さい大きさ（どの種類も、頭と終わりの詰め物が入る）
const MIN_BYTES: u64 = KIB;

/// いちばん大きい大きさ（名前の書き間違いでディスクを埋めないため）
const MAX_BYTES: u64 = 1024 * MIB;

/// 終わりの詰め物の行の長さ（改行を含むバイト数）
const PAD_WIDTH: u64 = 80;

/// 入力の種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 短い行のログのようなテキスト
    Log,
    /// 改行のない 1 行の JSON（英数だけ）
    LineAscii,
    /// 改行のない 1 行の JSON（日本語まじり）
    LineJa,
    /// Markdown
    Markdown,
    /// Rust のコード
    Rust,
    /// CSV
    Csv,
    /// 差分の対の片方
    Diff(Side),
}

/// 差分の対のどちらか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// 元
    Old,
    /// 元の [`DIFF_EVERY`] 行ごとに 1 行を別の行に替えたもの
    New,
}

/// 名前の形（頭・終わり・種類）。大きさはそのあいだに書く
const SHAPES: [(&str, &str, Kind); 8] = [
    ("log-", ".txt", Kind::Log),
    ("line-ascii-", ".json", Kind::LineAscii),
    ("line-ja-", ".json", Kind::LineJa),
    ("md-", ".md", Kind::Markdown),
    ("rust-", ".rs", Kind::Rust),
    ("csv-", ".csv", Kind::Csv),
    ("diff-", "-old.txt", Kind::Diff(Side::Old)),
    ("diff-", "-new.txt", Kind::Diff(Side::New)),
];

/// 作る入力の 1 つ（種類と大きさ）。名前と 1 対 1
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenSpec {
    kind: Kind,
    bytes: u64,
}

impl GenSpec {
    /// 名前（`log-10m.txt`）を読む。知らない形・読めない大きさは失敗
    pub fn parse(name: &str) -> Result<Self, String> {
        let unknown = || {
            format!(
                "unknown generated input {name:?} (expected e.g. log-10m.txt, line-ascii-256k.json, \
                 line-ja-1m.json, md-500k.md, rust-500k.rs, csv-10m.csv, diff-10m-old.txt)"
            )
        };
        let spec = SHAPES
            .iter()
            .find_map(|&(prefix, suffix, kind)| {
                let size = name.strip_prefix(prefix)?.strip_suffix(suffix)?;
                Some(parse_size(size).map(|bytes| Self { kind, bytes }))
            })
            .ok_or_else(unknown)?
            .map_err(|error| format!("generated input {name:?}: {error}"))?;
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

    /// 場面の `source` を読む。[`SOURCE_PREFIX`] で始まらなければ、ここで作る入力ではない（`None`）
    pub fn from_source(source: &str) -> Option<Result<Self, String>> {
        source.strip_prefix(SOURCE_PREFIX).map(Self::parse)
    }

    /// 名前（[`GenSpec::parse`] で読むと元に戻る）
    pub fn name(&self) -> String {
        let (prefix, suffix) = SHAPES
            .iter()
            .find(|(_, _, kind)| *kind == self.kind)
            .map_or(("", ""), |&(prefix, suffix, _)| (prefix, suffix));
        format!("{prefix}{}{suffix}", size_label(self.bytes))
    }

    /// 種類
    #[cfg_attr(not(test), expect(dead_code, reason = "今はテストだけが使う"))]
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// できるファイルの大きさ（バイト。ちょうど）
    pub const fn bytes(&self) -> u64 {
        self.bytes
    }

    /// 同じ種類で、大きさを `max`（`256k` のような書き方）までに縮めたもの。もう小さければそのまま。
    /// 場面が腐っていないかだけを速く見るとき用（名前が変わるので、中身は元の入力の頭とは別物）
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "入力を縮めて流す口（これから足す）が使う")
    )]
    pub fn capped(&self, max: &str) -> Result<Self, String> {
        let max = parse_size(max)?;
        Ok(Self {
            kind: self.kind,
            bytes: self.bytes.min(max),
        })
    }

    /// 乱数の種（名前の FNV-1a）。差分の対は、同じ行の列から作るので 2 つで同じ種
    fn seed(&self) -> u64 {
        match self.kind {
            Kind::Diff(_) => fnv1a(format!("diff-{}.txt", size_label(self.bytes)).as_bytes()),
            _ => fnv1a(self.name().as_bytes()),
        }
    }

    /// 中身を `out` に書き、書いた全体の FNV-1a（64 ビット）を返す。`out` は自分でまとめて書くもの
    /// （`BufWriter`・`Vec<u8>`）を渡す
    pub fn write_to<W: Write>(&self, out: W) -> io::Result<u64> {
        let mut sink = Sink {
            out,
            hash: Fnv1a::new(),
            written: 0,
        };
        let mut rng = Rng::new(self.seed());
        match self.kind {
            Kind::LineAscii => self.one_line(&mut rng, &mut sink, false)?,
            Kind::LineJa => self.one_line(&mut rng, &mut sink, true)?,
            Kind::Log => {
                let mut clock = 0;
                self.blocks(&mut sink, 1, dashes, |_, out| {
                    log_line(&mut rng, &mut clock, out);
                })?;
            }
            Kind::Diff(side) => {
                // 替える行は別の乱数から作る。元の乱数はどちらの側でも同じだけ進めるので、ほかの行は対で同じになる
                let mut other = Rng::new(self.seed() ^ 0x5555_5555_5555_5555);
                let mut clock = 0;
                self.blocks(&mut sink, 1, dashes, |index, out| {
                    log_line(&mut rng, &mut clock, out);
                    if side == Side::New && index % DIFF_EVERY == DIFF_EVERY - 1 {
                        out.clear();
                        changed_line(&mut other, clock, out);
                    }
                })?;
            }
            Kind::Markdown => self.blocks(&mut sink, 1, dots, |index, out| {
                markdown_block(&mut rng, index, out);
            })?,
            Kind::Rust => self.blocks(&mut sink, 1, rust_pad, |index, out| {
                rust_block(&mut rng, index, out);
            })?,
            Kind::Csv => self.blocks(&mut sink, CSV_PAD_MIN, csv_pad, |index, out| {
                csv_row(&mut rng, index, out);
            })?,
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

    /// 改行のない 1 行の JSON を、ちょうどの大きさで書く（終わりは英数の詰め物の項目）
    fn one_line<W: Write>(
        &self,
        rng: &mut Rng,
        sink: &mut Sink<W>,
        japanese: bool,
    ) -> io::Result<()> {
        const HEAD: &str = r#"{"id":1,"status":"paid","items":["#;
        const PAD_OPEN: &str = r#",{"pad":""#;
        const PAD_CLOSE: &str = r#""}]}"#;
        const FILL: [u8; 4096] = [b'x'; 4096];
        // 項目と詰め物の字に使える残り
        let mut left = self
            .bytes
            .saturating_sub(len(HEAD) + len(PAD_OPEN) + len(PAD_CLOSE));
        sink.put(HEAD.as_bytes())?;
        let mut item = String::new();
        loop {
            item.clear();
            if sink.written > len(HEAD) {
                item.push(',');
            }
            line_item(rng, japanese, &mut item);
            if len(&item) > left {
                break;
            }
            sink.put(item.as_bytes())?;
            left -= len(&item);
        }
        sink.put(PAD_OPEN.as_bytes())?;
        while left > 0 {
            let chunk = usize::try_from(left).map_or(FILL.len(), |left| left.min(FILL.len()));
            sink.put(FILL.get(..chunk).unwrap_or(&FILL))?;
            left -= len_of(chunk);
        }
        sink.put(PAD_CLOSE.as_bytes())
    }

    /// 行のかたまり（`block` が 1 回に書く、改行で終わる 1 行以上）を入るだけ並べ、残りを詰め物の行で埋める。
    /// `pad_min` は詰め物の 1 行に要るバイト数（改行を含む）、`pad` は指定のバイト数ちょうどの詰め物（改行を除く）
    fn blocks<W: Write>(
        &self,
        sink: &mut Sink<W>,
        pad_min: u64,
        pad: fn(usize) -> String,
        mut block: impl FnMut(u64, &mut String),
    ) -> io::Result<()> {
        let mut text = String::new();
        let mut index = 0;
        loop {
            text.clear();
            block(index, &mut text);
            if sink.written + len(&text) + pad_min > self.bytes {
                break;
            }
            sink.put(text.as_bytes())?;
            index += 1;
        }
        // 残りは pad_min 以上。終わりの 1 行が pad_min を下回らないように切る
        let mut left = self.bytes.saturating_sub(sink.written);
        while left > 0 {
            let line = if left < PAD_WIDTH + pad_min {
                left
            } else {
                PAD_WIDTH
            };
            let body = usize::try_from(line - 1).unwrap_or(0);
            sink.put(pad(body).as_bytes())?;
            sink.put(b"\n")?;
            left -= line;
        }
        Ok(())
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

/// 入力の置き場の根（`<target>/perf/v<版>`）。この下の `gen/<名前>` に作るので、場面の `source` を探すフォルダとして
/// そのまま渡せる。版ごとに分けるので、作り方を変えても古いファイルを取り違えない
pub fn root_dir(target: &Path) -> PathBuf {
    target.join("perf").join(format!("v{GEN_VERSION}"))
}

/// 用意できた入力
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    /// ファイルの場所
    pub path: PathBuf,
    /// 中身の FNV-1a（64 ビット）
    pub fnv: u64,
    /// 前に作ったものをそのまま使ったか
    pub reused: bool,
}

/// `root` の下の `gen/<名前>` に入力を用意する。前に作ったものが残っていて中身が確かなら、作り直さない
pub fn ensure(root: &Path, spec: &GenSpec) -> Result<Input, String> {
    ensure_as(root, &spec.name(), spec)
}

/// [`ensure`] と同じだが、ファイルの名前を `name` にする（場面の指す名前のまま、縮めた入力を置くとき）。
///
/// 作ったときの FNV-1a を隣の `<名前>.fnv` に書いておき、次からは、大きさが合い、ファイルを読み直した FNV-1a が
/// それと合えば使い回す（途中で切れた・書き換わったファイルを測らないため）。作るときは別の名前に書いてから
/// 名前を替えるので、途中で止まっても半端なファイルは残らない
pub fn ensure_as(root: &Path, name: &str, spec: &GenSpec) -> Result<Input, String> {
    let folder = root.join(SOURCE_PREFIX.trim_end_matches('/'));
    let path = folder.join(name);
    let note = folder.join(format!("{name}.fnv"));
    if let Some(fnv) = kept(&path, &note, spec.bytes()) {
        return Ok(Input {
            path,
            fnv,
            reused: true,
        });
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
        fnv,
        reused: false,
    })
}

/// 前に作ったファイルが確かなら、その FNV-1a。なければ・大きさや中身が控えと合わなければ `None`
fn kept(path: &Path, note: &Path, bytes: u64) -> Option<u64> {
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
    (hash.finish() == noted).then_some(noted)
}

/// FNV-1a（64 ビット）を少しずつ計算する
#[derive(Debug)]
pub struct Fnv1a(u64);

impl Fnv1a {
    /// 何も読んでいない状態
    pub const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    /// `bytes` を続きとして読む
    pub fn update(&mut self, bytes: &[u8]) {
        let mut hash = self.0;
        for &byte in bytes {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 = hash;
    }

    /// ここまでの値
    pub const fn finish(&self) -> u64 {
        self.0
    }
}

/// `bytes` の FNV-1a（64 ビット）
pub fn fnv1a(bytes: &[u8]) -> u64 {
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

// 語の一覧。どこにでもある買い物の品名・店・地名のような、当たり障りのないものだけ
const STORES: [&str; 12] = [
    "駅前店",
    "北口店",
    "南口店",
    "中央店",
    "川沿い店",
    "坂の上店",
    "港店",
    "公園前店",
    "本町店",
    "東通り店",
    "西通り店",
    "橋のたもと店",
];
const REGIONS: [&str; 6] = ["北", "東", "中央", "西", "南", "島"];
const ITEM_HEADS: [&str; 8] = [
    "有機",
    "特選",
    "徳用",
    "限定",
    "新",
    "無添加",
    "減塩",
    "季節の",
];
const ITEM_BODIES: [&str; 14] = [
    "緑茶 ティーバッグ",
    "ほうじ茶",
    "コーヒー豆 中煎り",
    "水",
    "しょうゆ",
    "みそ",
    "ボールペン 黒",
    "コピー用紙",
    "電池 単3",
    "タオル",
    "洗剤 詰め替え",
    "米",
    "ノート 横罫",
    "せんべい",
];
const ITEM_SIZES: [&str; 6] = ["20袋入", "500g", "1kg", "6本", "12個入", "100枚"];
const CATEGORIES: [&str; 5] = ["食品", "飲料", "日用品", "文具", "菓子"];
const PAYMENTS: [&str; 5] = ["CARD", "CASH", "QR", "INVOICE", "BANK"];
const NOTES: [&str; 8] = [
    "急ぎ",
    "午前中",
    "贈り物の包み",
    "領収書あり",
    "再配達",
    "玄関先に置く",
    "検品済み",
    "在庫を確認中",
];
const ASCII_HEADS: [&str; 8] = [
    "organic", "select", "value", "limited", "new", "plain", "light", "seasonal",
];
const ASCII_BODIES: [&str; 14] = [
    "green tea bags",
    "roasted tea",
    "coffee beans medium",
    "water",
    "soy sauce",
    "miso",
    "ball pen black",
    "copy paper",
    "AA batteries",
    "towel",
    "detergent refill",
    "rice",
    "ruled notebook",
    "rice cracker",
];
const ASCII_NOTES: [&str; 8] = [
    "rush",
    "morning slot",
    "gift wrap",
    "receipt needed",
    "redelivery",
    "leave at door",
    "inspected",
    "checking stock",
];
const LEVELS: [&str; 7] = [
    "INFO ", "INFO ", "INFO ", "DEBUG", "DEBUG", "WARN ", "ERROR",
];
const SNAKE: [&str; 10] = [
    "order", "stock", "basket", "receipt", "shelf", "price", "store", "item", "label", "total",
];
const CAMEL: [&str; 10] = [
    "Order", "Stock", "Basket", "Receipt", "Shelf", "Price", "Store", "Item", "Label", "Total",
];
const RUST_TYPES: [&str; 5] = ["u32", "u64", "String", "bool", "Option<u32>"];
const JOINTS: [&str; 3] = ["、", ", ", " / "];

/// 1 行の JSON の項目 1 つ
fn line_item(rng: &mut Rng, japanese: bool, out: &mut String) {
    let sku = rng.below(30_000);
    let (head, body, note) = if japanese {
        (
            rng.pick(&ITEM_HEADS),
            rng.pick(&ITEM_BODIES),
            rng.pick(&NOTES),
        )
    } else {
        (
            rng.pick(&ASCII_HEADS),
            rng.pick(&ASCII_BODIES),
            rng.pick(&ASCII_NOTES),
        )
    };
    let (quantity, price) = (rng.range(1, 100), rng.range(100, 50_000));
    put!(
        out,
        r#"{{"sku":"P-{sku:05}","name":"{head} {body}","qty":{quantity},"price":{price},"note":"{note}"}}"#
    );
}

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

/// 差分の対で、替えた側に入る 1 行（元のどの行とも違う形）
fn changed_line(rng: &mut Rng, clock: u64, out: &mut String) {
    log_head(rng, clock, out);
    put!(
        out,
        "書き換えた行 note={} revision={}\n",
        rng.pick(&NOTES),
        rng.below(100_000)
    );
}

/// 品名（日本語）
fn item_name(rng: &mut Rng) -> String {
    format!(
        "{}{} {}",
        rng.pick(&ITEM_HEADS),
        rng.pick(&ITEM_BODIES),
        rng.pick(&ITEM_SIZES)
    )
}

/// CSV の列の数
const CSV_COLUMNS: usize = 12;

/// CSV の詰め物の 1 行に要るバイト数（区切りのカンマと改行）
const CSV_PAD_MIN: u64 = 12;

/// CSV の 1 行（0 行目は見出し）。備考はたいてい空で、ときどきクォート（中にカンマ・`""`）
fn csv_row(rng: &mut Rng, index: u64, out: &mut String) {
    if index == 0 {
        out.push_str("注文ID,注文日,店,地域,客,品名,分類,数量,単価,金額,支払い,備考\n");
        return;
    }
    let (quantity, price) = (rng.range(1, 500), rng.range(10, 5000) * 10);
    put!(
        out,
        "ORD-{index:07},2031-{:02}-{:02},{},{},C-{:06},{},{},{quantity},{price},{},{},",
        rng.range(1, 13),
        rng.range(1, 29),
        rng.pick(&STORES),
        rng.pick(&REGIONS),
        rng.below(200_000),
        item_name(rng),
        rng.pick(&CATEGORIES),
        quantity * price,
        rng.pick(&PAYMENTS)
    );
    match rng.below(100) {
        0..70 => {}
        70..92 => out.push_str(rng.pick(&NOTES)),
        92..97 => {
            put!(out, "\"{}, {}\"", rng.pick(&NOTES), rng.pick(&NOTES));
        }
        _ => {
            put!(out, "\"客より \"\"{}\"\" とのこと\"", rng.pick(&NOTES));
        }
    }
    out.push('\n');
}

/// Markdown のかたまり 1 つ（0 番目は題。あとは見出し・段落・箇条書き・表・コードブロック・引用のどれか）。
/// どれも空の行で終わる
fn markdown_block(rng: &mut Rng, index: u64, out: &mut String) {
    if index == 0 {
        out.push_str("# 買い物の覚え書き\n\n");
        return;
    }
    match rng.below(8) {
        0 => {
            put!(out, "## {}の{}\n", rng.pick(&STORES), rng.pick(&CATEGORIES));
        }
        1 => {
            for _ in 0..rng.range(3, 7) {
                put!(out, "- {} × {}\n", item_name(rng), rng.range(1, 20));
            }
        }
        2 => {
            out.push_str("| 品名 | 数量 | 単価 |\n| --- | ---: | ---: |\n");
            for _ in 0..rng.range(2, 6) {
                put!(
                    out,
                    "| {} | {} | {} |\n",
                    item_name(rng),
                    rng.range(1, 100),
                    rng.range(10, 5000) * 10
                );
            }
        }
        3 => {
            out.push_str("```json\n{\n");
            put!(out, "  \"store\": \"{}\",\n", rng.pick(&STORES));
            put!(out, "  \"items\": {},\n", rng.range(1, 40));
            put!(out, "  \"payment\": \"{}\"\n", rng.pick(&PAYMENTS));
            out.push_str("}\n```\n");
        }
        4 => {
            put!(
                out,
                "> {}は「{}」とのこと。\n",
                rng.pick(&STORES),
                rng.pick(&NOTES)
            );
        }
        _ => {
            for _ in 0..rng.range(1, 4) {
                markdown_sentence(rng, out);
            }
        }
    }
    out.push('\n');
}

/// Markdown の段落の 1 行（強調・コード・リンクが混ざる）
fn markdown_sentence(rng: &mut Rng, out: &mut String) {
    match rng.below(4) {
        0 => {
            put!(
                out,
                "{}で**{}**を {} つ買った。支払いは `{}`。\n",
                rng.pick(&STORES),
                item_name(rng),
                rng.range(1, 10),
                rng.pick(&PAYMENTS)
            );
        }
        1 => {
            put!(
                out,
                "Picked up {} {} at the branch, *{}*.\n",
                rng.pick(&ASCII_HEADS),
                rng.pick(&ASCII_BODIES),
                rng.pick(&ASCII_NOTES)
            );
        }
        2 => {
            put!(
                out,
                "{}の棚の並びは[一覧](https://example.com/shelves/{})を見る。\n",
                rng.pick(&CATEGORIES),
                rng.below(1000)
            );
        }
        _ => {
            put!(
                out,
                "{}の地域では{}がよく出る。次は{}も頼む。\n",
                rng.pick(&REGIONS),
                item_name(rng),
                item_name(rng)
            );
        }
    }
}

/// Rust のコードのかたまり 1 つ（0 番目はファイルの頭。あとは構造体・`impl`・関数・定数・列挙・テストのどれか）。
/// 名前に番号を付けるので、かたまりどうしで名前がぶつからない。どれも空の行で終わる
fn rust_block(rng: &mut Rng, index: u64, out: &mut String) {
    if index == 0 {
        out.push_str("//! 買い物の帳面（作り話のコード）\n\nuse std::collections::BTreeMap;\n\n");
        return;
    }
    let (snake, camel) = (rng.pick(&SNAKE), rng.pick(&CAMEL));
    match rng.below(6) {
        0 => {
            put!(
                out,
                "/// {}の{}\n",
                rng.pick(&STORES),
                rng.pick(&CATEGORIES)
            );
            put!(
                out,
                "#[derive(Debug, Clone, PartialEq)]\npub struct {camel}{index} {{\n"
            );
            for field in 0..rng.range(2, 6) {
                put!(
                    out,
                    "    pub {}_{field}: {},\n",
                    rng.pick(&SNAKE),
                    rng.pick(&RUST_TYPES)
                );
            }
            out.push_str("}\n");
        }
        1 => {
            put!(out, "impl {camel}{index} {{\n");
            put!(out, "    /// {}を数える\n", item_name(rng));
            put!(
                out,
                "    pub fn {snake}_count(&self, extra: u32) -> u32 {{\n"
            );
            put!(out, "        let base = {};\n", rng.range(1, 500));
            out.push_str("        base.saturating_add(extra)\n    }\n}\n");
        }
        2 => rust_function(rng, snake, index, out),
        3 => {
            put!(
                out,
                "const {}_{index}: [&str; 3] = [\"{}\", \"{}\", \"{}\"];\n",
                snake.to_uppercase(),
                rng.pick(&ITEM_BODIES),
                rng.pick(&ASCII_BODIES),
                rng.pick(&STORES)
            );
        }
        4 => {
            put!(out, "/// {}の支払い\n", rng.pick(&REGIONS));
            put!(
                out,
                "#[derive(Debug, Clone, Copy)]\nenum {camel}Kind{index} {{\n"
            );
            for payment in PAYMENTS {
                let (first, rest) = payment.split_at(1);
                put!(out, "    {first}{},\n", rest.to_lowercase());
            }
            out.push_str("}\n");
        }
        _ => {
            let (left, right) = (rng.range(1, 1000), rng.range(1, 1000));
            put!(out, "#[test]\nfn {snake}_{index}_adds_up() {{\n");
            out.push_str("    let mut totals = BTreeMap::new();\n");
            put!(
                out,
                "    totals.insert(\"{}\", {left}_u64 + {right});\n",
                rng.pick(&ASCII_BODIES)
            );
            put!(
                out,
                "    assert_eq!(totals.values().sum::<u64>(), {});\n}}\n",
                left + right
            );
        }
    }
    out.push('\n');
}

/// Rust の関数 1 つ（行コメント・`match`・文字列・マクロ・クロージャ）
fn rust_function(rng: &mut Rng, snake: &str, index: u64, out: &mut String) {
    put!(out, "// {}\n", rng.pick(&NOTES));
    put!(
        out,
        "fn {snake}_{index}(amount: u64, lines: &[&str]) -> String {{\n"
    );
    put!(out, "    let limit = {};\n", rng.range(100, 50_000));
    out.push_str("    match amount {\n");
    put!(
        out,
        "        0 => String::from(\"{}\"),\n",
        rng.pick(&NOTES)
    );
    out.push_str(
        "        amount if amount > limit => format!(\"{amount} > {limit} ({})\", lines.len()),\n",
    );
    put!(
        out,
        "        _ => lines.iter().map(|line| line.trim()).collect::<Vec<_>>().join(\"{}\"),\n",
        rng.pick(&JOINTS)
    );
    out.push_str("    }\n}\n");
}

/// 詰め物（ログ・差分）: `-` を並べる
fn dashes(length: usize) -> String {
    "-".repeat(length)
}

/// 詰め物（Markdown）: `.` を並べる（`-` を並べると、上の段落が見出しになってしまう）
fn dots(length: usize) -> String {
    ".".repeat(length)
}

/// 詰め物（Rust）: 行コメント。2 字に足りなければ空白
fn rust_pad(length: usize) -> String {
    match length.checked_sub(2) {
        Some(rest) => format!("//{}", "-".repeat(rest)),
        None => " ".repeat(length),
    }
}

/// 詰め物（CSV）: 列の数を保ち、終わりの列（備考）を `x` で埋める
fn csv_pad(length: usize) -> String {
    let commas = CSV_COLUMNS - 1;
    format!(
        "{}{}",
        ",".repeat(commas),
        "x".repeat(length.saturating_sub(commas))
    )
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

    /// 大きさを当てはめた、全部の種類の名前
    fn names(size: &str) -> Vec<String> {
        SHAPES
            .iter()
            .map(|(prefix, suffix, _)| format!("{prefix}{size}{suffix}"))
            .collect()
    }

    /// CSV の 1 行の列の数（クォートの中のカンマは区切りにしない。`""` はクォートの中の `"`）
    fn csv_fields(line: &str) -> usize {
        let mut quoted = false;
        1 + line
            .chars()
            .filter(|&ch| {
                quoted ^= ch == '"';
                ch == ',' && !quoted
            })
            .count()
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
            ("log-10m.txt", Kind::Log, 10 * MIB),
            ("log-100m.txt", Kind::Log, 100 * MIB),
            ("line-ascii-256k.json", Kind::LineAscii, 256 * KIB),
            ("line-ascii-10m.json", Kind::LineAscii, 10 * MIB),
            ("line-ja-1m.json", Kind::LineJa, 1_000_000),
            ("md-20m.md", Kind::Markdown, 20 * MIB),
            ("md-500k.md", Kind::Markdown, 500_000),
            ("rust-500k.rs", Kind::Rust, 500_000),
            ("rust-1024k.rs", Kind::Rust, MIB),
            ("csv-10m.csv", Kind::Csv, 10 * MIB),
            ("diff-10m-old.txt", Kind::Diff(Side::Old), 10 * MIB),
            ("diff-10m-new.txt", Kind::Diff(Side::New), 10 * MIB),
            ("log-1k.txt", Kind::Log, KIB),
            ("log-1024m.txt", Kind::Log, 1024 * MIB),
        ];
        for (name, kind, bytes) in cases {
            let spec = GenSpec::parse(name).unwrap();
            assert_eq!((spec.kind(), spec.bytes()), (kind, bytes), "{name}");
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
            "json-10m.json",
            "line-10m.json",
            "diff-10m.txt",
            "diff-10m-mid.txt",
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

    #[test]
    fn caps_the_size() {
        let big = GenSpec::parse("md-20m.md").unwrap();
        assert_eq!(big.capped("256k").unwrap().name(), "md-256k.md");
        let small = GenSpec::parse("md-64k.md").unwrap();
        assert_eq!(small.capped("256k").unwrap(), small);
        assert!(big.capped("big").is_err());
    }

    /// 同じ名前なら、何度作っても同じ。種類・大きさ（= 名前 = 種）が違えば違う
    #[test]
    fn same_name_same_bytes() {
        let all: Vec<Vec<u8>> = names("8k").iter().map(|name| made(name)).collect();
        for (name, bytes) in names("8k").iter().zip(&all) {
            assert_eq!(&made(name), bytes, "{name}");
        }
        for (index, one) in all.iter().enumerate() {
            for other in all.iter().skip(index + 1) {
                assert_ne!(one, other);
            }
        }
        // 大きさを変えると種が変わるので、頭の 4 KiB のうちにもう違う（小さいほうの頭を切り出したものにはならない）
        for (small, large) in all.iter().zip(names("9k")) {
            assert_ne!(small[..4096], made(&large)[..4096], "{large}");
        }
    }

    /// どの種類も、どの大きさでも、ちょうどその大きさになる（終わりの詰め物の境目を 1 KiB 刻みで通す）
    #[test]
    fn exact_size_at_every_boundary() {
        for kib in 1..=24 {
            for name in names(&format!("{kib}k")) {
                assert_eq!(len(&text(&name)), kib * KIB, "{name}");
            }
        }
        for name in names("500k") {
            assert_eq!(made(&name).len(), 500_000, "{name}");
        }
    }

    /// 作り方を変えたのに [`GEN_VERSION`] を上げ忘れると、ここが落ちる（値を直すときは版も上げる）
    #[test]
    fn bytes_are_pinned_to_the_version() {
        assert_eq!(GEN_VERSION, 1);
        let pinned: [(&str, u64); 8] = [
            ("log-64k.txt", 0xd00f_c6b5_1534_91fd),
            ("line-ascii-64k.json", 0xacdc_177e_cbc5_2859),
            ("line-ja-64k.json", 0x8b8f_4302_3a5a_f5e1),
            ("md-64k.md", 0xcb0d_ce4d_affd_5187),
            ("rust-64k.rs", 0x27a3_e30f_e02c_4f81),
            ("csv-64k.csv", 0x5d75_9057_0b2b_951f),
            ("diff-64k-old.txt", 0xeca8_e0bb_9e7d_575a),
            ("diff-64k-new.txt", 0x8403_7c74_a575_e25e),
        ];
        for (name, fnv) in pinned {
            let now = fnv1a(&made(name));
            assert_eq!(now, fnv, "{name}: {now:#018x}");
        }
    }

    #[test]
    fn one_line_has_no_line_break() {
        for (name, japanese) in [
            ("line-ascii-64k.json", false),
            ("line-ja-64k.json", true),
            ("line-ascii-1k.json", false),
            ("line-ja-1k.json", true),
        ] {
            let text = text(name);
            assert!(!text.contains(['\n', '\r']), "{name}");
            assert!(text.starts_with(r#"{"id":1,"status":"paid","items":[{"sku":"P-"#));
            assert!(text.ends_with(r#""}]}"#), "{name}");
            assert!(text.contains(r#"},{"pad":""#), "{name}");
            assert_eq!(text.is_ascii(), !japanese, "{name}");
            // 文字列の中に括弧も引用符も入れていないので、数が合えば閉じている
            for (open, close) in [('{', '}'), ('[', ']')] {
                assert_eq!(text.matches(open).count(), text.matches(close).count());
            }
            assert_eq!(text.matches('"').count() % 2, 0);
        }
        // 日本語まじりは、同じバイト数で字が少ない
        let (ascii, japanese) = (text("line-ascii-64k.json"), text("line-ja-64k.json"));
        assert!(japanese.chars().count() * 10 < ascii.chars().count() * 9);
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
        // 場面がキーで打って探せる、英数の語
        assert!(text.contains("timeout") && text.contains("order=ORD-"));
    }

    #[test]
    fn markdown_has_every_kind_of_block() {
        let text = text("md-64k.md");
        assert!(text.starts_with("# ") && text.ends_with('\n'));
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.iter().all(|line| line.len() <= 400));
        for head in ["## ", "- ", "| ", "> ", "```json"] {
            assert!(lines.iter().any(|line| line.starts_with(head)), "{head}");
        }
        // コードブロックは開いたら閉じる
        let fences = lines.iter().filter(|line| line.starts_with("```")).count();
        assert!(fences > 0 && fences % 2 == 0, "{fences}");
        assert!(text.contains("**") && text.contains("](https://example.com/"));
        assert!(lines.iter().any(|line| !line.is_ascii()));
    }

    #[test]
    fn rust_has_closed_blocks() {
        let text = text("rust-64k.rs");
        assert!(text.starts_with("//! ") && text.ends_with('\n'));
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.iter().all(|line| line.len() <= 200));
        for part in [
            "pub struct ",
            "impl ",
            "fn ",
            "const ",
            "enum ",
            "#[test]",
            "format!(",
            "/// ",
        ] {
            assert!(text.contains(part), "{part}");
        }
        // 括弧は、文字列の中のものも対で書いているので、数が合えば閉じている
        for (open, close) in [('{', '}'), ('(', ')'), ('[', ']')] {
            assert_eq!(text.matches(open).count(), text.matches(close).count());
        }
        // 終わりの詰め物はコメント（か空白だけの行）
        let last = lines.last().unwrap();
        assert!(last.starts_with("//") || last.trim().is_empty(), "{last:?}");
        assert!(lines.iter().any(|line| !line.is_ascii()));
    }

    #[test]
    fn csv_keeps_the_columns() {
        for size in ["1k", "2k", "3k", "64k"] {
            let text = text(&format!("csv-{size}.csv"));
            assert!(text.starts_with("注文ID,") && text.ends_with('\n'));
            for line in text.lines() {
                assert_eq!(csv_fields(line), CSV_COLUMNS, "{line:?}");
                assert!(line.len() <= 300);
            }
        }
        let text = text("csv-64k.csv");
        // クォートの中のカンマと `""` がある
        assert!(
            text.lines()
                .any(|line| line.split(',').count() > CSV_COLUMNS)
        );
        assert!(text.contains("\"\""));
        // 金額 = 数量 × 単価
        let row: Vec<&str> = text.lines().nth(1).unwrap().split(',').collect();
        let number = |index: usize| row[index].parse::<u64>().unwrap();
        assert_eq!(number(7) * number(8), number(9));
    }

    #[test]
    fn diff_pair_differs_every_few_lines() {
        let (old, new) = (text("diff-64k-old.txt"), text("diff-64k-new.txt"));
        assert_eq!(old.len(), new.len());
        let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
        // 終わりの詰め物の手前まで（替えた行は長さが違うので、終わりは対でずれる）
        let body = old.len().min(new.len()) - 40;
        assert!(body > 400, "{body}");
        let mut changed = 0;
        for (index, (old, new)) in old.iter().zip(&new).take(body).enumerate() {
            if len_of(index) % DIFF_EVERY == DIFF_EVERY - 1 {
                assert_ne!(old, new, "line {index}");
                changed += 1;
            } else {
                assert_eq!(old, new, "line {index}");
            }
        }
        assert_eq!(changed, len_of(body) / DIFF_EVERY);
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

        let first = ensure(&root, &spec).unwrap();
        assert_eq!(first.path, root.join("gen/log-4k.txt"));
        assert!(!first.reused);
        assert_eq!(first.fnv, fnv1a(&expected));
        assert_eq!(fs::read(&first.path).unwrap(), expected);
        assert!(!root.join("gen/log-4k.txt.partial").exists());

        let again = ensure(&root, &spec).unwrap();
        assert!(again.reused);
        assert_eq!((&again.path, again.fnv), (&first.path, first.fnv));

        // 大きさは同じで中身が違う
        let mut broken = expected.clone();
        broken[100] ^= 1;
        fs::write(&first.path, &broken).unwrap();
        assert_eq!(ensure(&root, &spec).unwrap(), first);
        assert_eq!(fs::read(&first.path).unwrap(), expected);

        // 途中で切れた
        fs::write(&first.path, &expected[..1000]).unwrap();
        assert_eq!(ensure(&root, &spec).unwrap(), first);

        // 控えがない・読めない
        fs::remove_file(root.join("gen/log-4k.txt.fnv")).unwrap();
        assert_eq!(ensure(&root, &spec).unwrap(), first);
        fs::write(root.join("gen/log-4k.txt.fnv"), "?\n").unwrap();
        assert_eq!(ensure(&root, &spec).unwrap(), first);
        assert!(ensure(&root, &spec).unwrap().reused);

        // 場面の指す名前のまま、縮めた入力を置く
        let large = GenSpec::parse("log-8k.txt").unwrap();
        let small = large.capped("2k").unwrap();
        let placed = ensure_as(&root, &large.name(), &small).unwrap();
        assert_eq!(placed.path, root.join("gen/log-8k.txt"));
        assert_eq!(fs::read(&placed.path).unwrap(), made("log-2k.txt"));
        // 同じ名前で大きさが違えば作り直す
        assert!(!ensure(&root, &large).unwrap().reused);
        assert_eq!(fs::read(&placed.path).unwrap(), made("log-8k.txt"));

        fs::remove_dir_all(&base).unwrap();
    }
}
