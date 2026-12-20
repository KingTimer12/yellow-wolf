//! Installing a game in the background: the blocking work and the launcher's install flow.

use crate::app::Launcher;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::v_flex;
use gpui_kit::{AppContext as _, Context, Entity, ParentElement as _, PathPromptOptions, SharedString, Styled as _, Window};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use wolf_archive::KeySpec;
use wolf_library::{Fetch, Installed, Library, LibraryError, Origin};
use wolf_sources::InstallError;

/// What to install from the library page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A folder, `.zip` or `.7z`.
    Path(PathBuf),
    /// An `http(s)` URL of an archive.
    Url(String),
}

/// Installs `target` into the library at `root` (blocking).
pub fn run_install(
    root: &Path,
    target: &Target,
    key: &KeySpec,
    progress: &mut dyn FnMut(&str),
) -> Result<Installed, LibraryError> {
    let mut lib = Library::open(root)?;
    match target {
        Target::Path(path) => {
            let abs = std::path::absolute(path).unwrap_or_else(|_| path.clone());
            let origin = Origin { source: format!("local:{}", abs.display()), ..Origin::default() };
            lib.install_path(path, origin, key, progress)
        }
        Target::Url(url) => {
            let origin = Origin { source: format!("url:{url}"), ..Origin::default() };
            lib.install_url(&Fetch { url: url.clone(), ..Fetch::default() }, origin, key, progress)
        }
    }
}

/// A blocking install that can be retried with another key.
pub(crate) type Job = Arc<dyn Fn(&KeySpec, &mut dyn FnMut(&str)) -> Result<Installed, InstallError> + Send + Sync>;

impl Launcher {
    pub(crate) fn is_installing(&self) -> bool {
        self.installing.is_some()
    }

    /// Asks for a file or folder, then installs it.
    pub(crate) fn pick_and_install(&mut self, directories: bool, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: !directories,
            directories,
            multiple: false,
            prompt: Some(if directories { "Instalar pasta" } else { "Instalar arquivo" }.into()),
        };
        let picked = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update_in(cx, |this, window, cx| this.install_target(Target::Path(path), window, cx));
        })
        .detach();
    }

    /// Opens the dialog that asks for a URL to install.
    pub(crate) fn ask_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("https://…/jogo.zip"));
        let this = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let (this, input) = (this.clone(), input.clone());
            dialog
                .title("Instalar de uma URL")
                .w(gpui_kit::px(480.))
                .child(v_flex().gap_2().child("Link direto para um .zip ou .7z do jogo.").child(Input::new(&input).id("url-input")))
                .footer(DialogFooter::new().child(Button::new("url-ok").primary().label("Instalar").on_click(
                    move |_, window, cx| {
                        let url = input.read(cx).value().trim().to_string();
                        if url.is_empty() {
                            return;
                        }
                        window.close_dialog(cx);
                        let _ = this.update(cx, |this, cx| this.install_target(Target::Url(url), window, cx));
                    },
                )))
        });
    }

    pub fn install_target(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        let job: Job = Arc::new(move |key, progress| Ok(run_install(&root, &target, key, progress)?));
        self.start_job(job, KeySpec::Auto, window, cx);
    }

    /// Runs `job` in the background, showing its progress; one job at a time.
    pub(crate) fn start_job(&mut self, job: Job, key: KeySpec, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_installing() {
            return;
        }
        self.installing = Some("Preparando…".into());
        cx.notify();
        let (tx, rx) = async_channel::unbounded::<String>();
        let work = {
            let job = job.clone();
            cx.background_spawn(async move {
                job(&key, &mut |msg: &str| {
                    let _ = tx.try_send(msg.to_string());
                })
            })
        };
        cx.spawn(async move |this, cx| {
            while let Ok(msg) = rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if this.is_installing() {
                        this.installing = Some(msg.into());
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| this.finish_job(result, job, window, cx));
        })
        .detach();
    }

    fn finish_job(&mut self, result: Result<Installed, InstallError>, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        self.installing = None;
        self.reload();
        cx.notify();
        match result {
            Ok(g) => window.push_notification(Notification::success(format!("“{}” instalado.", g.title)), cx),
            Err(InstallError::Library(e)) if e.needs_key() => self.ask_key(job, window, cx),
            Err(e) => {
                tracing::warn!("install failed: {e}");
                window.push_notification(Notification::error(format!("Falha na instalação: {e}")), cx);
            }
        }
    }

    /// The archive key was not detected: ask for it and retry.
    fn ask_key(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        let input: Entity<InputState> = cx.new(|cx| InputState::new(window, cx).placeholder("Chave do Data.wolf"));
        let this = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let (this, input, job) = (this.clone(), input.clone(), job.clone());
            dialog
                .title("Chave do arquivo")
                .w(gpui_kit::px(480.))
                .child(
                    v_flex()
                        .gap_2()
                        .child("Não foi possível abrir os arquivos .wolf deste jogo. Informe a chave para tentar de novo.")
                        .child(Input::new(&input).id("key-input")),
                )
                .footer(DialogFooter::new().child(Button::new("key-ok").primary().label("Tentar de novo").on_click(
                    move |_, window, cx| {
                        let key = input.read(cx).value().to_string();
                        if key.is_empty() {
                            return;
                        }
                        window.close_dialog(cx);
                        let job = job.clone();
                        let _ = this.update(cx, |this, cx| {
                            this.start_job(job, KeySpec::KeyString(key.into_bytes()), window, cx)
                        });
                    },
                )))
        });
    }
}

/// Progress text shown while installing.
pub(crate) type Progress = Option<SharedString>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use wolf_archive::KeySpec;

    fn game_folder(dir: &std::path::Path) {
        fs::create_dir_all(dir.join("Data/BasicData")).expect("dirs");
        fs::write(dir.join("Data/BasicData/Game.dat"), b"dat").expect("write");
    }

    #[test]
    fn run_install_installs_folder() {
        let src = tempfile::tempdir().expect("tempdir");
        game_folder(&src.path().join("My Game"));
        let root = tempfile::tempdir().expect("tempdir");
        let target = Target::Path(src.path().join("My Game"));
        let g = run_install(root.path(), &target, &KeySpec::Auto, &mut |_| {}).expect("installed");
        assert_eq!(g.id, "my-game");
        assert!(g.source.starts_with("local:"), "{}", g.source);
        assert!(root.path().join("my-game/Data/BasicData/Game.dat").is_file());
    }

    #[test]
    fn run_install_wrong_key_needs_key() {
        use fenriir::dxa::builder::Builder;
        use fenriir::dxa::header::Generation;
        let src = tempfile::tempdir().expect("tempdir");
        let mut b = Builder::new(Generation::V8).key(b"MyOwnKey");
        b.insert(b"BasicData/Game.dat", b"secret".to_vec()).expect("insert");
        fs::write(src.path().join("Data.wolf"), b.finish().expect("archive")).expect("write");
        let root = tempfile::tempdir().expect("tempdir");
        let target = Target::Path(src.path().to_path_buf());
        let err = run_install(root.path(), &target, &KeySpec::Auto, &mut |_| {}).expect_err("wrong key");
        assert!(err.needs_key(), "{err}");
        let ok = run_install(root.path(), &target, &KeySpec::KeyString(b"MyOwnKey".to_vec()), &mut |_| {});
        assert!(ok.is_ok(), "{ok:?}");
    }
}
