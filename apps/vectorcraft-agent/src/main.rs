//! `vectorcraft` in an agent's shell: the drawing the person has open in the VectorCraft window, for the agent beside
//! them.
//!
//! Every command acts on the open window; there is no document without one. Edits show on the person's canvas at once and
//! go into the undo history they share. The commands are the ones `clatch.json` declares, so a launcher can allow each on
//! its own.

mod args;
mod edit;
mod report;
mod window;

use std::io::Write as _;
use std::path::{Path, PathBuf};

use args::Args;
use base64::Engine as _;
use serde_json::{Map, Value, json};
use window::Window;

const HELP: &str = "\
vectorcraft: work on the drawing open in the VectorCraft window, beside the person

Edits appear on the canvas at once and share the window's undo history. Nothing reaches a file until `save` or `export`.
Coordinates are points, y down, from the first artboard's top left. Every object has a number (its id): `objects` lists
them, and the commands below take one id or several as 12,15.

usage: vectorcraft <command> [arguments]

See
  status                       the open documents, the artboards and what the person has selected
  objects [ids] [--depth N] [--kind Path]
                               the layers and shapes, top of the stack first, with place, size and paint
  look [file.png] [--window] [--size 1200] [--artboard N]
                               the artboard as a picture (--window: the whole app); prints the PNG's path

Draw and change
  new [WIDTHxHEIGHT] [name]    a new document in a new tab, such as `new 800x600 Poster`
  open <file>                  open a file (SVG, PDF, AI, VectorCraft, images and more) in a tab
  draw rect|ellipse x= y= width= height= [radius=] [fill=] [stroke=] [strokeWidth=] [opacity=] [name=]
  draw polygon cx= cy= radius= sides=      draw star cx= cy= radius1= radius2= points=
  draw line x1= y1= x2= y2=                draw path d=\"M 10 10 C 40 0 60 80 90 40 Z\"
                               colours are #rrggbb or none; prints the new object's id
  text <x> <y> <text> [size=] [font=] [color=] [justify=] [width= height=]
                               add type at a point, or in a box with width and height
  set <ids> key=value...       change objects: fill, stroke, strokeWidth, opacity, name, text, x, y, width, height
  transform <ids> [dx=] [dy=] [rotate=] [scale=] [scaleX=] [scaleY=] [reflect=vertical|horizontal] [copy=true]
  align <ids> left|center|right|top|middle|bottom [--to artboard|selection]
  order <ids> front|forward|backward|back
  group <ids>                  group objects; prints the group's id
  delete <ids>                 delete objects
  select <ids>|none            select objects in the person's window, to point at them
  undo                         take back the last change, yours or the person's; prints what it was
  redo                         make the undone change again

Keep
  save [file] [--replace]      save to the document's own file, or to a new one
  export <file> [--replace] [scale=2] [artboard=0]
                               write a PNG, SVG, PDF, JPG or other copy, by the file's extension

Everything else
  commands [word]              VectorCraft's commands (boolean shapes, effects, gradients, layers...), or those
                               about a word, with their parameters
  do <command> [key=value]...  run one of them, such as `do object.pathfinder.unite`; `do <command> --help` describes it
";

fn main() {
    let code = match run(std::env::args().skip(1)) {
        Ok(text) => {
            // A reader that stopped early (`| head`) is no failure.
            let _ = writeln!(std::io::stdout().lock(), "{}", text.trim_end());
            0
        }
        Err(why) => {
            let _ = writeln!(std::io::stderr().lock(), "vectorcraft: {why}");
            1
        }
    };
    std::process::exit(code);
}

fn run(mut argv: impl Iterator<Item = String>) -> Result<String, String> {
    let command = argv.next().unwrap_or_default();
    if matches!(command.as_str(), "" | "-h" | "--help" | "help") {
        return Ok(HELP.into());
    }
    let mut args = Args::parse(argv)?;
    if args.help && command != "do" {
        return Ok(HELP.into());
    }
    match command.as_str() {
        "status" => {
            args.finish()?;
            report::status(&mut Window::connect()?)
        }
        "objects" => report::objects(args),
        "look" => look(args),
        "new" => edit::new_document(args),
        "open" => {
            let path = absolute(&args.next("a file")?)?;
            args.finish()?;
            tool("open_file", json!({ "path": path }))
        }
        "draw" => edit::draw(args),
        "text" => edit::text(args),
        "set" => edit::set(args),
        "transform" => edit::transform(args),
        "align" => edit::align(args),
        "order" => edit::order(args),
        "group" => {
            let ids = ids(&args.next("the ids to group")?)?;
            args.finish()?;
            edit::on_selection(&mut Window::connect()?, &ids, "Group", "object.group", json!({}))
        }
        "delete" => {
            let ids = ids(&args.next("the ids to delete")?)?;
            args.finish()?;
            Window::connect()?.run("edit.clear", json!({ "ids": ids }))?;
            Ok(format!("deleted {}", list(&ids)))
        }
        "select" => {
            let which = args.next("the ids to select, or none")?;
            args.finish()?;
            let mut window = Window::connect()?;
            if which == "none" {
                window.run("select.none", json!({}))?;
                return Ok("nothing is selected".into());
            }
            let ids = ids(&which)?;
            window.run("select.set", json!({ "ids": ids }))?;
            Ok(format!("selected {}", list(&ids)))
        }
        "undo" => {
            args.finish()?;
            edit::step(&mut Window::connect()?, "edit.undo", "history", "undid")
        }
        "redo" => {
            args.finish()?;
            edit::step(&mut Window::connect()?, "edit.redo", "redo", "redid")
        }
        "save" => save(args),
        "export" => export(args),
        "commands" => {
            let word = args.next_if_any();
            args.finish()?;
            report::commands(&mut Window::connect()?, word.as_deref())
        }
        "do" => edit::run_command(args),
        _ => Err(format!("unknown command {command:?}: see `vectorcraft --help`")),
    }
}

/// Runs one tool on the window and prints its result.
fn tool(name: &str, args: Value) -> Result<String, String> {
    let content = Window::connect()?.tool(name, &args)?;
    show(&content, None)
}

fn look(mut args: Args) -> Result<String, String> {
    let out = args.next_if_any().map(|out| absolute(&out)).transpose()?;
    let whole_window = args.flag("window");
    let size = args.number("size")?.unwrap_or(1200);
    let artboard = args.number("artboard")?;
    args.finish()?;
    if whole_window && artboard.is_some() {
        return Err("--artboard picks an artboard; --window is the whole app".into());
    }
    let mut window = Window::connect()?;
    let content = if whole_window {
        window.tool("screenshot", &json!({ "window": true, "max_side": size }))?
    } else {
        let mut ask = json!({ "max_side": size });
        if let Some(artboard) = artboard {
            ask["artboard"] = json!(artboard);
        }
        window.tool("render_preview", &ask)?
    };
    show(&content, out.as_deref())
}

fn save(mut args: Args) -> Result<String, String> {
    let replace = args.flag("replace");
    let path = args.next_if_any().map(|path| absolute(&path)).transpose()?;
    args.finish()?;
    let mut window = Window::connect()?;
    let document = window.call("document.inspect", json!({ "depth": 0 }))?;
    let own = document["path"].as_str();
    match &path {
        Some(path) => keep_others(path, own, replace)?,
        None if own.is_none() => return Err("this document has no file yet: `vectorcraft save <file.vectorcraft>`".into()),
        None => {}
    }
    let mut ask = json!({});
    if let Some(path) = &path {
        ask["path"] = json!(path);
    }
    written(&window.tool("save_file", &ask)?)
}

fn export(mut args: Args) -> Result<String, String> {
    let replace = args.flag("replace");
    let path = absolute(&args.next("a file to write, such as out.png")?)?;
    let mut ask = Map::new();
    while let Some(given) = args.next_if_any() {
        let (key, value) = args::pair(&given)?;
        if !matches!(key, "scale" | "artboard" | "range" | "format" | "outlineText" | "selection") {
            return Err(format!("export takes no {key}: scale, artboard, range, format, outlineText or selection"));
        }
        ask.insert(key.into(), args::loose(key, value));
    }
    args.finish()?;
    keep_others(&path, None, replace)?;
    ask.insert("path".into(), json!(path));
    written(&Window::connect()?.tool("export", &Value::Object(ask))?)
}

/// A file that is there, other than the document's own, is only written over when asked for.
fn keep_others(path: &str, own: Option<&str>, replace: bool) -> Result<(), String> {
    if !replace && Path::new(path).exists() && own.is_none_or(|own| !same_file(own, path)) {
        return Err(format!("{path} is already there: choose another name, or pass --replace if the person wants it replaced"));
    }
    Ok(())
}

fn same_file(a: &str, b: &str) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// A save's or export's reply. Where the window has to ask the person something first, nothing is written yet.
fn written(content: &[Value]) -> Result<String, String> {
    let text = show(content, None)?;
    if let Ok(reply) = serde_json::from_str::<Value>(&text)
        && !reply["pending"].is_null()
    {
        return Err("nothing is written yet: VectorCraft is asking the person something in its window first".into());
    }
    if text.trim() == "\"cancelled\"" {
        return Err("nothing was written: it was cancelled".into());
    }
    Ok(text)
}

/// A tool's content blocks as text. Pictures go to files, as an agent reads those.
fn show(content: &[Value], out: Option<&str>) -> Result<String, String> {
    let picture = content.iter().find(|block| block["type"] == "image");
    let Some(picture) = picture else {
        let text: Vec<&str> = content.iter().filter_map(|block| block["text"].as_str()).collect();
        return Ok(text.join("\n"));
    };
    let data = picture["data"].as_str().ok_or("the window sent no picture")?;
    let png = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| format!("the picture can't be read: {e}"))?;
    let path = match out {
        Some(out) => PathBuf::from(out),
        None => picture_path()?,
    };
    // Never over a file that is there.
    let saved = std::fs::File::create_new(&path).and_then(|mut file| file.write_all(&png));
    saved.map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path.display().to_string())
}

/// A free name in the temporary folder.
fn picture_path() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("vectorcraft-looks");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    Ok(dir.join(format!("look-{now}-{}.png", std::process::id())))
}

/// `12` or `12,15` as object ids.
fn ids(text: &str) -> Result<Vec<u64>, String> {
    text.split(',')
        .map(|part| part.trim().parse().map_err(|_| format!("{text:?} is not an id, or ids such as 12,15 (`vectorcraft objects` lists them)")))
        .collect()
}

fn list(ids: &[u64]) -> String {
    ids.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
}

/// The window has a working folder of its own, so a path it gets has to be whole.
fn absolute(path: &str) -> Result<String, String> {
    std::path::absolute(Path::new(path)).map(|p| p.to_string_lossy().into_owned()).map_err(|e| format!("{path:?}: {e}"))
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_is_there_is_kept_unless_it_is_the_documents_own_or_replacing_is_asked_for() {
        let file = std::env::temp_dir().join(format!("vectorcraft-agent-keep-{}.svg", std::process::id()));
        std::fs::write(&file, "mine").unwrap();
        let path = file.to_string_lossy().into_owned();
        assert!(keep_others(&path, None, false).is_err());
        assert!(keep_others(&path, Some("elsewhere.svg"), false).is_err());
        assert!(keep_others(&path, Some(&path), false).is_ok());
        assert!(keep_others(&path, None, true).is_ok());
        std::fs::remove_file(&file).unwrap();
        assert!(keep_others(&path, None, false).is_ok(), "a new file is no one's work");
    }

    #[test]
    fn ids_are_numbers_and_anything_else_is_refused() {
        assert_eq!(ids("12, 15"), Ok(vec![12, 15]));
        for bad in ["", "a", "1,,2", "-1"] {
            assert!(ids(bad).is_err(), "{bad}");
        }
    }
}

#[cfg(test)]
mod manifest {
    use std::collections::BTreeSet;

    use super::HELP;

    /// The verbs `clatch.json` lets a person grant: each is its own permission.
    fn declared() -> BTreeSet<String> {
        let manifest: serde_json::Value = serde_json::from_str(include_str!("../../../clapp/clatch.json")).expect("clatch.json parses");
        manifest["connector"]["commands"]
            .as_array()
            .expect("connector.commands")
            .iter()
            .map(|command| command["name"].as_str().expect("a command name").to_owned())
            .collect()
    }

    /// `help` is the agent's only manual: it must describe every declared verb and no other.
    #[test]
    fn help_lists_exactly_the_declared_verbs() {
        // A verb starts its line, two spaces in; further indentation continues the line above.
        let listed: BTreeSet<String> = HELP
            .lines()
            .filter(|line| line.starts_with("  ") && line[2..].starts_with(|c: char| c.is_ascii_lowercase()))
            .filter_map(|line| line.split_whitespace().next())
            .map(str::to_owned)
            .collect();
        assert_eq!(listed, declared());
    }

    /// Every declared verb has a branch in the command runner, so a granted verb is never "unknown command". (Running the
    /// verbs would act on any VectorCraft window open on the machine, so the test reads the dispatch instead.)
    #[test]
    fn every_declared_verb_is_dispatched() {
        let source = include_str!("main.rs");
        let dispatch = &source[source.find("match command.as_str()").expect("the dispatch")..];
        for verb in declared() {
            assert!(dispatch.contains(&format!("\"{verb}\" =>")), "`{verb}` is declared in clatch.json but not dispatched");
        }
    }
}
