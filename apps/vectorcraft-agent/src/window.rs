//! The open VectorCraft window, found by the connection file it keeps in its data folder.

use std::path::PathBuf;

use craft::automation::args::{EnvNames, FlagNames};
use craft::automation::security::client_token;
use craft::control::agents::read_connection;
use serde_json::{Value, json};
use vectorcraft_mcp::{Backend, Remote, call_tool};

/// The app's name in `clatch.json`, which names its data folder.
const APP_ID: &str = "com.breksos.vectorcraft";
const NOT_RUNNING: &str = "VectorCraft is not running: start it with `clatch run com.breksos.vectorcraft`, or ask the person to open it in Clatch";

pub struct Window(Remote);

impl Window {
    pub fn connect() -> Result<Self, String> {
        let dir = data_dir().ok_or("no home folder to look for VectorCraft's data in")?;
        let connection = read_connection(&dir).map_err(|e| e.to_string())?.ok_or(NOT_RUNNING)?;
        let token =
            client_token(None, Some(&connection.token_file), &FlagNames::default(), &EnvNames::for_app("VECTORCRAFT")).map_err(|e| e.to_string())?;
        match Remote::connect(&format!("127.0.0.1:{}", connection.port), &token) {
            Ok(remote) => Ok(Self(remote)),
            // A file a crashed window left: nothing listens there now.
            Err(e) if e.to_string().contains("refused the token") => Err(format!("VectorCraft refused the connection: {e}")),
            Err(_) => Err(NOT_RUNNING.into()),
        }
    }

    /// One control method of the window.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.0.call(method, params)
    }

    /// One engine command: the window's own, on its active document and undo history.
    pub fn run(&mut self, command: &str, params: Value) -> Result<Value, String> {
        self.call("engine.execute", json!({ "command": command, "params": params }))
    }

    /// One of the MCP server's tools on the window; gives its content blocks.
    pub fn tool(&mut self, name: &str, args: &Value) -> Result<Vec<Value>, String> {
        let result = call_tool(&mut self.0, name, args);
        if result.is_error {
            let text: Vec<&str> = result.content.iter().filter_map(|block| block["text"].as_str()).collect();
            return Err(text.join("\n"));
        }
        Ok(result.content)
    }
}

/// The folder the launcher gives the app. An agent's shell has no variable for it, and looks where the launcher keeps it.
fn data_dir() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    set("CLATCH_DATA_DIR").or_else(|| {
        let home = if cfg!(windows) { set("USERPROFILE") } else { set("HOME") };
        home.map(|home| home.join(".clatch").join("appdata").join(APP_ID))
    })
}
