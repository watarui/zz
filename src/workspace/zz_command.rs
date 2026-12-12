//! パレットの「シェルコマンドを入れる」（`zz: install shell command`）: 端末から zz を開く `zz` コマンドを外界
//! （[`crate::host::Host::install_zz_command`]）に入れてもらい、どうなったかをステータスバーで知らせる。
//! 置き方（macOS のリンクと管理者の権限・Linux は何もしない）は [`crate::zz_command`]。
//!
//! 知らせは今の口（`show_info` / `show_error`）を通す（ログの `notice.shown` はその口が書く。パスは知らせの値なので、
//! ログの debug の行には出ない）。利用者が管理者のパスワードのダイアログを取り消したときは、何も知らせない（自分で
//! 取り消した操作をエラーとして見せない）。

use gpui_kit::{Context, Window};
use zz_core::i18n::Message;
use zz_core::message;

use super::Workspace;
use super::actions::InstallShellCommand;
use crate::zz_command::{Installed, NotInstalled};

impl Workspace {
    /// `zz` コマンドを入れて（裏で。管理者のパスワードを尋ねている間も画面を止めない）、どうなったかを知らせる
    /// （[`InstallShellCommand`] の受け口）
    pub(super) fn install_zz_command(
        &mut self,
        _: &InstallShellCommand,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let installing = self.host.install_zz_command();
        cx.spawn(async move |this, cx| {
            let installed = installing.await;
            let _ = this.update(cx, |this, cx| this.tell_installed(installed, cx));
        })
        .detach();
    }

    /// 入れた結果を知らせる（入れた・もう入っている・パッケージが入れている・入れられない。取り消したら知らせない）
    fn tell_installed(&self, installed: Result<Installed, NotInstalled>, cx: &mut Context<Self>) {
        match installed {
            Ok(Installed::Linked(path)) => {
                self.show_info(
                    &message!("Installed the zz command: {}", path.display()),
                    cx,
                );
            }
            Ok(Installed::Already(path)) => {
                self.show_info(
                    &message!("The zz command is already installed: {}", path.display()),
                    cx,
                );
            }
            Ok(Installed::ByPackage) => {
                self.show_info(
                    &Message::new("The zz command is installed by the package"),
                    cx,
                );
            }
            Err(NotInstalled::Canceled) => {}
            Err(NotInstalled::Failed(message)) => self.show_error(&message, cx),
        }
    }
}
