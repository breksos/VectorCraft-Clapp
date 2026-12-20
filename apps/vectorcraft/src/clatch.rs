//! VectorCraft as a clapp: started by the Clatch launcher (`vectorcraft app`), beside the person's agent.
//!
//! The launcher's control pipe tells the app when to end, and carries to the agent what the person does in the window
//! (`vectorcraft_ui_egui::person`). The agent works on the open documents through `vectorcraft-agent`, which finds this
//! window's control channel by the connection file in the data folder the launcher gives every app.
//!
//! The window is VectorCraft's own, with everything it keeps in that data folder, so an installed VectorCraft is left
//! alone.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use clapp_pipe::{Client, SignalDecl, SignalType};
use craft::control::agents::{Connection, TOKEN_FILE, remove_connection, write_connection};
use serde_json::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use vectorcraft_ui_egui::VectorcraftApp;
use vectorcraft_ui_egui::person::{EDITED, VIEW};

/// The app's name in `clatch.json`.
const APP_ID: &str = "com.breksos.vectorcraft";
/// The argument `clatch.json` starts the app with.
pub const APP_MODE: &str = "app";
/// How long the launcher may take to answer before the window opens.
const HANDSHAKE: Duration = Duration::from_secs(10);

/// The link to the launcher, while the app runs.
#[derive(Clone)]
pub struct Link {
    data_dir: PathBuf,
    reports: UnboundedSender<(&'static str, Value)>,
    /// The launcher asked the app to end, or is gone.
    quit: Arc<AtomicBool>,
    /// Wakes the window, once there is one.
    window: Arc<OnceLock<egui::Context>>,
}

/// Whether `argv` (the program's arguments, without its name) opens the window. `--version` and `--help` only print,
/// and need no launcher; anything else (a file to open, `app`, no argument) is the window.
pub fn opens_window(argv: &[std::ffi::OsString]) -> bool {
    let mut before_files = argv.iter().take_while(|a| *a != "--");
    !before_files.any(|a| a == "--version" || a == "--help" || a == "-h")
}

/// Whether the launcher's development hatch (`CLATCH_STANDALONE`) is on and compiled in (the `standalone` feature, off in
/// shipped builds): the window runs with no launcher.
pub fn standalone() -> bool {
    cfg!(feature = "standalone") && std::env::var_os("CLATCH_STANDALONE").is_some()
}

/// Whether Clatch looks after the app: it started it, or the development hatch stands in for it.
pub fn managed(link: Option<&Link>) -> bool {
    link.is_some() || standalone()
}

/// The folder the window keeps its data in when it runs standalone: `CLATCH_DATA_DIR` when that is an absolute path,
/// else `None` (the app's own folders).
pub fn standalone_data_dir() -> Option<PathBuf> {
    let dir = std::env::var_os("CLATCH_DATA_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from);
    dir.filter(|dir| standalone() && dir.is_absolute())
}

/// Starts the window under the launcher. Started by Clatch (its token is in the environment) it connects and returns the
/// link; with `CLATCH_STANDALONE` set it returns `None` and the window runs with no launcher; started any other way it
/// has Clatch start the app and ends this process, and when Clatch can't it is an error: the app never opens bare.
/// Runs that open no window (`--version`, `--help`) return `None` at once. Call it before any other thread runs: the
/// token the launcher passed is taken out of the environment.
pub fn connect(argv: &[std::ffi::OsString]) -> Result<Option<Link>, String> {
    if !opens_window(argv) {
        return Ok(None);
    }
    if clapp_pipe::clatch_init(APP_ID).map_err(|e| format!("VectorCraft runs under Clatch, which didn't start it: {e}"))? {
        std::process::exit(0);
    }
    let Some(identity) = clapp_pipe::Identity::from_env() else {
        // Not wired: the development hatch, or there would have been a hand-over above.
        return if standalone() { Ok(None) } else { Err("Clatch gave no address to connect to".into()) };
    };
    let data_dir = std::env::var_os("CLATCH_DATA_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from);
    let data_dir = data_dir.filter(|dir| dir.is_absolute()).ok_or("Clatch gave no data folder (CLATCH_DATA_DIR)")?;
    std::fs::create_dir_all(&data_dir).map_err(|e| format!("{}: {e}", data_dir.display()))?;
    let (reports, outgoing) = unbounded_channel();
    let link = Link { data_dir, reports, quit: Arc::default(), window: Arc::default() };
    let (connected, handshake) = sync_channel(1);
    let pipe = link.clone();
    std::thread::Builder::new()
        .name("clatch".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => runtime,
                Err(e) => return drop(connected.send(Err(e.to_string()))),
            };
            runtime.block_on(async {
                match Client::connect(identity, &signals()).await {
                    Ok(client) => {
                        let _ = connected.send(Ok(()));
                        serve(client, outgoing).await;
                        pipe.ask_to_quit();
                    }
                    Err(e) => drop(connected.send(Err(e.to_string()))),
                }
            });
        })
        .map_err(|e| e.to_string())?;
    handshake.recv_timeout(HANDSHAKE).map_err(|_| "Clatch didn't answer".to_string())??;
    Ok(Some(link))
}

/// The signals `clatch.json` declares.
fn signals() -> [SignalDecl; 2] {
    let signal = |id: &str, signal_type| SignalDecl { id: id.into(), signal_type };
    [signal(VIEW, SignalType::Buffered), signal(EDITED, SignalType::Context)]
}

/// Answers the launcher and passes the reports on, until the launcher ends the app or is gone.
async fn serve(mut client: Client, mut outgoing: UnboundedReceiver<(&'static str, Value)>) {
    loop {
        tokio::select! {
            ended = client.serve() => {
                if let Err(e) = ended {
                    log::warn!("Clatch: {e}");
                }
                return;
            }
            Some((signal, report)) = outgoing.recv() => {
                if let Err(e) = client.signal(signal, report).await {
                    log::warn!("Clatch: the {signal} signal wasn't sent: {e}");
                }
            }
        }
    }
}

impl Link {
    /// The folder for everything the app keeps.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// A control channel on a free port, with a new token in a file only the person's account can read.
    pub fn control(&self) -> Result<(u16, String), String> {
        let file = self.token_file();
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", file.display())),
            _ => {}
        }
        let token = craft::automation::security::server_token(None, Some(&file)).map_err(|e| e.to_string())?;
        Ok((0, token))
    }

    fn token_file(&self) -> PathBuf {
        self.data_dir.join(TOKEN_FILE)
    }

    /// Joins the window to the launcher: its control channel listens on `port`.
    pub fn attach(&self, ctx: &egui::Context, app: &mut VectorcraftApp, port: u16) -> Result<(), String> {
        let connection = Connection::new(port, self.token_file(), env!("CARGO_PKG_VERSION"));
        write_connection(&self.data_dir, &connection).map_err(|e| e.to_string())?;
        let _ = self.window.set(ctx.clone());
        app.quit_asked = Some(Arc::clone(&self.quit));
        let reports = self.reports.clone();
        app.listen_to_person(Box::new(move |signal, report| {
            // The pipe's end is gone only once the app has been asked to end.
            let _ = reports.send((signal, report));
        }));
        Ok(())
    }

    /// The window is closing: agents find no window any more.
    pub fn detach(&self) {
        remove_connection(&self.data_dir, std::process::id());
    }

    /// Asks the window to end, as the launcher does at shutdown and when its pipe drops: the window keeps every unsaved
    /// document in its recovery copies (in the data folder, offered at the next start) and exits without a question; when
    /// it can't keep them all, it asks the person as its own Quit does (`VectorcraftApp::tick`).
    fn ask_to_quit(&self) {
        self.quit.store(true, Ordering::Relaxed);
        if let Some(ctx) = self.window.get() {
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    /// A signal the app sends must be declared with the same id and type, or the launcher drops it; one declared and
    /// never sent is a promise the agent waits on.
    #[test]
    fn the_signals_sent_are_the_signals_the_manifest_declares() {
        let manifest: Value = serde_json::from_str(include_str!("../../../clapp/clatch.json")).expect("clatch.json parses");
        let declared = manifest["connector"]["signals"].as_array().expect("connector.signals");
        let mut declared = declared.clone();
        let mut sent: Vec<Value> = super::signals().iter().map(|signal| json!(signal)).collect();
        declared.sort_by_key(|signal| signal["id"].to_string());
        sent.sort_by_key(|signal| signal["id"].to_string());
        assert_eq!(sent, declared);
    }

    fn args(words: &[&str]) -> Vec<std::ffi::OsString> {
        words.iter().map(std::ffi::OsString::from).collect()
    }

    /// A launch that only prints needs no launcher; every other launch is the window, which only opens under one.
    #[test]
    fn only_the_runs_that_print_open_no_window() {
        for printing in [["--version"], ["-h"], ["--help"]] {
            assert!(!super::opens_window(&args(&printing)), "{printing:?}");
        }
        assert!(!super::opens_window(&args(&["--safe-mode", "--version"])));
        for window in [&[][..], &["app"], &["drawing.svg"], &["--control", "0"], &["--", "--version"]] {
            assert!(super::opens_window(&args(window)), "{window:?}");
        }
    }

    /// The id the app registers under is the manifest's.
    #[test]
    fn the_app_registers_under_the_manifest_id() {
        let manifest: Value = serde_json::from_str(include_str!("../../../clapp/clatch.json")).expect("clatch.json parses");
        assert_eq!(manifest["id"], json!(super::APP_ID));
        assert_eq!(manifest["launch"]["args"], json!([super::APP_MODE]));
    }
}
