//! 画面のない sway へ、仮想のキーボードとマウスとしてつなぐ Wayland のクライアント。
//!
//! キーボードは `zwp_virtual_keyboard_v1`、マウスは `zwlr_virtual_pointer_v1`（どちらも sway が持っている）。
//!
//! - **キー配列は US を 1 つだけ**、つないだときに渡す。文字はその配列の物理のキー（keycode）を引いて押し、大文字や
//!   `?` は Shift のキーを押してから打つ。修飾キーも本物のキーとして押し、押している修飾の状態（`modifiers`）を
//!   そのつど送る。zz からは実際のキーボードで打ったのと同じに見える（`wtype` は打つ文字ごとに配列を作り直し、
//!   `G` を Shift なしの 1 つのキーとして送るので、GPUI では Shift の付かない `g` に見える）
//! - **zz を起動する前につなぐ**。席（seat）にキーボードがない間に起動すると、zz はキーボードを持たないまま始まり、
//!   あとからつないだ最初のキーを取りこぼす（`wtype` を 1 回ずつ起こして送ると、最初の `G` や Space が届かない）
//! - つなぐ先は sway の一時フォルダのソケットを直に指す（利用者の画面の `WAYLAND_DISPLAY` は見ない）

use std::fs::File;
use std::os::fd::AsFd as _;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_pointer, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};
use xkbcommon::xkb;

use super::keys::{Key, Modifier, Stroke};

/// 1 つのキーを押す・離す・修飾の状態を変えるごとの間（ms）。速すぎると、2 回押しの判定などが実際の打鍵と違ってくる
const EVENT_GAP: Duration = Duration::from_millis(8);

/// キーを押してから離すまでの間（キーのくり返しが始まる時間よりずっと短く）
const HOLD: Duration = Duration::from_millis(20);

/// xkb の keycode と、Linux の入力のキーの番号（`virtual_keyboard.key` に渡す）の差
const EVDEV_OFFSET: u32 = 8;

/// ホイールの 1 目盛りの回る量（libinput の既定の 15 度。軸の値の単位）
const WHEEL_STEP: f64 = 15.0;

/// `wl_keyboard.keymap_format.xkb_v1`
const KEYMAP_FORMAT_XKB_V1: u32 = 1;

/// 押す・離す（`wl_keyboard.key_state`）
const PRESSED: u32 = 1;
const RELEASED: u32 = 0;

/// Wayland のイベントは使わない（作るだけ・送るだけ）ので、受け取る側は空
struct Quiet;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Quiet {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Quiet: ignore wl_seat::WlSeat);
delegate_noop!(Quiet: ZwpVirtualKeyboardManagerV1);
delegate_noop!(Quiet: ZwpVirtualKeyboardV1);
delegate_noop!(Quiet: ZwlrVirtualPointerManagerV1);
delegate_noop!(Quiet: ZwlrVirtualPointerV1);

/// 仮想のキーボードとマウス
pub struct Input {
    queue: EventQueue<Quiet>,
    keyboard: ZwpVirtualKeyboardV1,
    pointer: ZwlrVirtualPointerV1,
    keymap: Keymap,
    /// 渡したキー配列のファイル（zz が読むまで開いておく）
    _keymap_file: File,
    /// 画面の大きさ（論理ピクセル。マウスの位置の範囲）
    extent: [u32; 2],
    started: Instant,
}

impl Input {
    /// sway のソケット `socket` へつなぎ、キーボードとマウスを作る。キー配列は `keymap_path` に書いて渡す
    pub fn connect(socket: &Path, keymap_path: &Path, extent: [u32; 2]) -> Result<Self, String> {
        let stream = UnixStream::connect(socket)
            .map_err(|error| format!("connect to {}: {error}", socket.display()))?;
        let connection = Connection::from_socket(stream).map_err(|error| error.to_string())?;
        let (globals, mut queue) =
            registry_queue_init::<Quiet>(&connection).map_err(|error| error.to_string())?;
        let handle = queue.handle();
        let bind_error = |name: &str| {
            let name = name.to_string();
            move |error| format!("{name}: {error}")
        };
        let seat: wl_seat::WlSeat = globals
            .bind(&handle, 1..=1, ())
            .map_err(bind_error("wl_seat"))?;
        let keyboards: ZwpVirtualKeyboardManagerV1 = globals
            .bind(&handle, 1..=1, ())
            .map_err(bind_error("zwp_virtual_keyboard_manager_v1"))?;
        let pointers: ZwlrVirtualPointerManagerV1 = globals
            .bind(&handle, 1..=2, ())
            .map_err(bind_error("zwlr_virtual_pointer_manager_v1"))?;

        let keymap = Keymap::us()?;
        // 受け取る側は渡した大きさの分を読み、終わりの NUL までを 1 つの文字列とみなす
        let mut text = keymap.text.clone().into_bytes();
        text.push(0);
        let file_error = |error| format!("{}: {error}", keymap_path.display());
        std::fs::write(keymap_path, &text).map_err(file_error)?;
        let keymap_file = File::open(keymap_path).map_err(file_error)?;
        let size = u32::try_from(text.len()).map_err(|error| error.to_string())?;

        let keyboard = keyboards.create_virtual_keyboard(&seat, &handle, ());
        keyboard.keymap(KEYMAP_FORMAT_XKB_V1, keymap_file.as_fd(), size);
        let pointer = pointers.create_virtual_pointer(Some(&seat), &handle, ());
        queue
            .roundtrip(&mut Quiet)
            .map_err(|error| format!("virtual keyboard: {error}"))?;
        Ok(Self {
            queue,
            keyboard,
            pointer,
            keymap,
            _keymap_file: keymap_file,
            extent,
            started: Instant::now(),
        })
    }

    /// 打鍵を順に送り、sway が受け取り終えるまで待つ
    pub fn type_strokes(&mut self, strokes: &[Stroke]) -> Result<(), String> {
        for stroke in strokes {
            if let Key::Modifier(modifier) = stroke.key {
                // 修飾キーだけを押して離す（実際のキーボードと同じく、押している間は修飾の状態も変わる）
                let keycode = self.keymap.modifier_keycode(modifier)?;
                self.key(keycode, PRESSED);
                self.set_modifiers(&[modifier]);
                sleep(HOLD);
                self.key(keycode, RELEASED);
                self.set_modifiers(&[]);
                self.sync()?;
                continue;
            }
            let (keycode, modifiers) = self.keymap.resolve(stroke)?;
            let mut held = Vec::new();
            for modifier in modifiers {
                self.key(self.keymap.modifier_keycode(modifier)?, PRESSED);
                held.push(modifier);
                self.set_modifiers(&held);
            }
            self.key(keycode, PRESSED);
            sleep(HOLD);
            self.key(keycode, RELEASED);
            while let Some(modifier) = held.pop() {
                self.key(self.keymap.modifier_keycode(modifier)?, RELEASED);
                self.set_modifiers(&held);
            }
            self.sync()?;
        }
        Ok(())
    }

    /// マウスを `at`（論理ピクセル）へ動かす
    pub fn move_to(&mut self, at: [f64; 2]) -> Result<(), String> {
        let [width, height] = self.extent;
        let x = clamp_to_pixels(at[0], width);
        let y = clamp_to_pixels(at[1], height);
        self.pointer
            .motion_absolute(self.time(), x, y, width, height);
        self.pointer.frame();
        self.sync()
    }

    /// マウスを `at` へ動かし、`button` を押して離す
    pub fn click(&mut self, at: [f64; 2], button: u32) -> Result<(), String> {
        self.move_to(at)?;
        sleep(EVENT_GAP);
        self.pointer
            .button(self.time(), button, wl_pointer::ButtonState::Pressed);
        self.pointer.frame();
        self.sync()?;
        sleep(HOLD);
        self.pointer
            .button(self.time(), button, wl_pointer::ButtonState::Released);
        self.pointer.frame();
        self.sync()
    }

    /// ホイールを縦に `notches` 目盛り回す（正は下へ）。1 目盛りずつ、実際のホイールと同じく
    /// 「ホイールから・目盛りつき」の出来事として送る
    pub fn wheel(&mut self, notches: i32) -> Result<(), String> {
        let direction = notches.signum();
        for _ in 0..notches.unsigned_abs() {
            self.pointer.axis_source(wl_pointer::AxisSource::Wheel);
            self.pointer.axis_discrete(
                self.time(),
                wl_pointer::Axis::VerticalScroll,
                f64::from(direction) * WHEEL_STEP,
                direction,
            );
            self.pointer.frame();
            self.sync()?;
            sleep(HOLD);
        }
        Ok(())
    }

    fn key(&self, keycode: u32, state: u32) {
        self.keyboard
            .key(self.time(), keycode - EVDEV_OFFSET, state);
        sleep(EVENT_GAP);
    }

    fn set_modifiers(&self, held: &[Modifier]) {
        let depressed = held.iter().fold(0, |mask, modifier| {
            mask | self.keymap.modifier_mask(*modifier)
        });
        self.keyboard.modifiers(depressed, 0, 0, 0);
        sleep(EVENT_GAP);
    }

    /// 送ったものを sway が処理し終えるまで待つ（sway から zz へ届ける順は、これで保たれる）
    fn sync(&mut self) -> Result<(), String> {
        self.queue
            .roundtrip(&mut Quiet)
            .map(drop)
            .map_err(|error| format!("wayland: {error}"))
    }

    /// 入力の時刻（ms。つないでからの経過）
    fn time(&self) -> u32 {
        u32::try_from(self.started.elapsed().as_millis()).unwrap_or(u32::MAX)
    }
}

/// 位置を画素の整数にする（画面の外は端に寄せる）
fn clamp_to_pixels(value: f64, extent: u32) -> u32 {
    let max = f64::from(extent.saturating_sub(1));
    // 範囲に収めたあとなので、丸めても u32 に入る
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0..=extent-1 に収めてから丸める"
    )]
    let pixels = value.clamp(0.0, max).round() as u32;
    pixels
}

/// US 配列のキー配列と、文字から物理のキーを引く表
struct Keymap {
    /// 仮想のキーボードに渡す、キー配列の全文
    text: String,
    keymap: xkb::Keymap,
}

impl Keymap {
    /// US 配列（`evdev` の規則・`pc105`）
    fn us() -> Result<Self, String> {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(
            &context,
            "evdev",
            "pc105",
            "us",
            "",
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .ok_or("cannot compile the US keymap (is xkeyboard-config installed?)")?;
        let text = keymap.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1);
        Ok(Self { text, keymap })
    }

    /// 打鍵を、押すキー（xkb の keycode）と、押したままにする修飾キーにする。
    /// 文字が Shift の段にあるなら Shift を足す
    fn resolve(&self, stroke: &Stroke) -> Result<(u32, Vec<Modifier>), String> {
        let mut modifiers = stroke.modifiers.clone();
        let keycode = match stroke.key {
            Key::Char(c) => {
                let (keycode, level) = self
                    .find(xkb::utf32_to_keysym(u32::from(c)))
                    .ok_or_else(|| format!("{c:?} is not on the US keyboard"))?;
                if level == 1 && !modifiers.contains(&Modifier::Shift) {
                    modifiers.push(Modifier::Shift);
                    modifiers.sort_unstable();
                }
                keycode
            }
            Key::Named(name) => self.named(name)?,
            Key::Modifier(modifier) => return Ok((self.modifier_keycode(modifier)?, Vec::new())),
        };
        Ok((keycode, modifiers))
    }

    /// 修飾キー（左側）の keycode
    fn modifier_keycode(&self, modifier: Modifier) -> Result<u32, String> {
        self.named(modifier.keysym_name())
    }

    /// keysym の名前から、それを 1 段目に持つキー
    fn named(&self, name: &str) -> Result<u32, String> {
        let keysym = xkb::keysym_from_name(name, xkb::KEYSYM_NO_FLAGS);
        match self.find(keysym) {
            Some((keycode, 0)) => Ok(keycode),
            _ => Err(format!("{name} is not on the US keyboard")),
        }
    }

    /// keysym を出すキーと段（0 = そのまま、1 = Shift）。いちばん小さな keycode の、いちばん低い段を選ぶ
    /// （テンキーなど同じ文字を出すキーがほかにあっても、主なキーが選ばれる）
    fn find(&self, keysym: xkb::Keysym) -> Option<(u32, u32)> {
        if keysym.raw() == 0 {
            return None;
        }
        let first = self.keymap.min_keycode().raw();
        let last = self.keymap.max_keycode().raw();
        for level in 0..2 {
            for raw in first..=last {
                let keycode = xkb::Keycode::new(raw);
                if self
                    .keymap
                    .key_get_syms_by_level(keycode, 0, level)
                    .contains(&keysym)
                {
                    return Some((raw, level));
                }
            }
        }
        None
    }

    /// 修飾の状態のビット
    fn modifier_mask(&self, modifier: Modifier) -> u32 {
        let name = match modifier {
            Modifier::Control => xkb::MOD_NAME_CTRL,
            Modifier::Shift => xkb::MOD_NAME_SHIFT,
            Modifier::Alt => xkb::MOD_NAME_ALT,
            Modifier::Super => xkb::MOD_NAME_LOGO,
        };
        let index = self.keymap.mod_get_index(name);
        if index == xkb::MOD_INVALID {
            0
        } else {
            1 << index
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::keys;
    use super::*;

    /// evdev の番号（`linux/input-event-codes.h`）
    const KEY_G: u32 = 34;
    const KEY_SLASH: u32 = 53;
    const KEY_SPACE: u32 = 57;
    const KEY_ENTER: u32 = 28;
    const KEY_LEFTSHIFT: u32 = 42;

    fn resolve(source: &str) -> (u32, Vec<Modifier>) {
        let keymap = Keymap::us().unwrap();
        let strokes = keys::parse(source).unwrap();
        let (keycode, modifiers) = keymap.resolve(&strokes[0]).unwrap();
        (keycode - EVDEV_OFFSET, modifiers)
    }

    #[test]
    fn capitals_and_symbols_are_typed_with_shift_like_a_real_keyboard() {
        assert_eq!(resolve("g"), (KEY_G, vec![]));
        assert_eq!(resolve("G"), (KEY_G, vec![Modifier::Shift]));
        assert_eq!(resolve("/"), (KEY_SLASH, vec![]));
        assert_eq!(resolve("?"), (KEY_SLASH, vec![Modifier::Shift]));
        assert_eq!(resolve("<S-g>"), (KEY_G, vec![Modifier::Shift]));
    }

    #[test]
    fn named_keys_and_modifiers() {
        assert_eq!(resolve("<Space>"), (KEY_SPACE, vec![]));
        assert_eq!(resolve("<C-Enter>"), (KEY_ENTER, vec![Modifier::Control]));
        assert_eq!(resolve("<Shift>"), (KEY_LEFTSHIFT, vec![]));
        let keymap = Keymap::us().unwrap();
        assert_ne!(keymap.modifier_mask(Modifier::Shift), 0);
        assert_ne!(
            keymap.modifier_mask(Modifier::Shift),
            keymap.modifier_mask(Modifier::Control)
        );
        assert!(keymap.text.contains("xkb_keymap"));
    }

    #[test]
    fn positions_stay_on_the_screen() {
        assert_eq!(clamp_to_pixels(-5.0, 100), 0);
        assert_eq!(clamp_to_pixels(10.4, 100), 10);
        assert_eq!(clamp_to_pixels(500.0, 100), 99);
    }
}
