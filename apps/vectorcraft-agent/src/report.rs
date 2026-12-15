//! What the agent reads of the window: the documents, the objects in them and the commands.

use std::fmt::Write as _;

use serde_json::{Value, json};

use crate::args::Args;
use crate::window::Window;
use crate::{ids, pretty};

/// The most selected objects `status` describes.
const MAX_SELECTED: usize = 20;
/// The most characters of a text object or a command's parameters printed in a list.
const MAX_LINE: usize = 600;

/// The open documents, the one in front and what the person has selected in it.
pub fn status(window: &mut Window) -> Result<String, String> {
    let ui = window.call("ui.inspect", json!({}))?;
    let in_front = ui["activeDocument"].as_u64();
    let documents: Vec<Value> = ui["documents"]
        .as_array()
        .into_iter()
        .flatten()
        .zip(0u64..)
        .map(|(d, i)| json!({ "title": d["title"], "unsaved": d["dirty"], "inFront": in_front == Some(i) }))
        .collect();
    let dialogs: Vec<Value> = ui["dialogs"].as_array().into_iter().flatten().map(|d| json!(d["title"].as_str().or(d["kind"].as_str()))).collect();
    let mut report = json!({ "documents": documents });
    if !dialogs.is_empty() {
        report["openDialogs"] = json!(dialogs);
    }
    if report["documents"].as_array().is_none_or(Vec::is_empty) {
        report["note"] = json!("no document is open: `vectorcraft new 800x600` or `vectorcraft open <file>`");
        return Ok(pretty(&report));
    }
    let document = window.call("document.inspect", json!({ "depth": 0 }))?;
    for key in ["title", "path", "units", "artboards", "selectionBounds"] {
        if !document[key].is_null() {
            report[key] = document[key].clone();
        }
    }
    let selection = document["selection"].as_array().cloned().unwrap_or_default();
    let selected = if selection.is_empty() {
        Vec::new()
    } else {
        let first: Vec<&Value> = selection.iter().take(MAX_SELECTED).collect();
        let nodes = window.call("document.inspect", json!({ "ids": first, "depth": 0 }))?;
        nodes["nodes"].as_array().into_iter().flatten().map(line).collect()
    };
    report["selected"] = json!(selected);
    if selection.len() > MAX_SELECTED {
        report["selectedCount"] = json!(selection.len());
    }
    let last = document["history"].as_array().and_then(|h| h.last());
    report["lastChange"] = json!(last);
    Ok(pretty(&report))
}

/// The layers and objects, one line each.
pub fn objects(mut args: Args) -> Result<String, String> {
    let which = args.next_if_any().map(|w| ids(&w)).transpose()?;
    let depth = args.number("depth")?;
    let kind = args.option("kind");
    args.finish()?;
    let mut ask = json!({});
    if let Some(which) = which {
        ask["ids"] = json!(which);
    }
    if let Some(depth) = depth {
        ask["depth"] = json!(depth);
    }
    if let Some(kind) = kind {
        ask["kind"] = json!(kind);
    }
    let document = Window::connect()?.call("document.inspect", ask)?;
    if document.is_null() {
        return Err("no document is open".into());
    }
    let mut text = String::new();
    for (i, a) in document["artboards"].as_array().into_iter().flatten().enumerate() {
        let _ = writeln!(
            text,
            "artboard {i} {:?} at {},{} size {}x{}",
            a["name"].as_str().unwrap_or_default(),
            num(&a["x"]),
            num(&a["y"]),
            num(&a["width"]),
            num(&a["height"])
        );
    }
    let top = if document["layers"].is_array() { &document["layers"] } else { &document["nodes"] };
    for node in top.as_array().into_iter().flatten() {
        tree(&mut text, node, 0);
    }
    if top.as_array().is_none_or(Vec::is_empty) {
        text.push_str("(no objects)\n");
    }
    Ok(text)
}

fn tree(text: &mut String, node: &Value, level: usize) {
    let _ = writeln!(text, "{}{}", "  ".repeat(level), line(node));
    for child in node["children"].as_array().into_iter().flatten() {
        tree(text, child, level.saturating_add(1));
    }
}

/// A length or place, without a needless fraction.
fn num(value: &Value) -> String {
    match value.as_f64() {
        Some(n) => format!("{}", (n * 100.0).round() / 100.0),
        None => "?".into(),
    }
}

/// One object: id, kind, name, place, size and paint.
fn line(node: &Value) -> String {
    let mut out = format!("{} {} {:?}", node["id"], node["kind"].as_str().unwrap_or("object"), node["name"].as_str().unwrap_or_default());
    let b = &node["bounds"];
    if b.is_object() {
        let _ = write!(out, " at {},{} size {}x{}", num(&b["x"]), num(&b["y"]), num(&b["width"]), num(&b["height"]));
    }
    for key in ["fill", "stroke"] {
        if let Some(paint) = node[key].as_str() {
            let _ = write!(out, " {key}={paint}");
        }
    }
    if node["stroke"].as_str().is_some_and(|s| !s.eq_ignore_ascii_case("none")) {
        let _ = write!(out, " strokeWidth={}", num(&node["strokeWidth"]));
    }
    if !node["opacityPct"].is_null() {
        let _ = write!(out, " opacity={}", num(&node["opacityPct"]));
    }
    if let Some(words) = node["text"].as_str() {
        let _ = write!(out, " text={:?}", words.chars().take(MAX_LINE).collect::<String>());
    }
    if node["visible"] == json!(false) {
        out.push_str(" (hidden)");
    }
    if node["locked"] == json!(true) {
        out.push_str(" (locked)");
    }
    if let Some(count) = node["childCount"].as_u64() {
        let _ = write!(out, " ({count} inside)");
    }
    out
}

/// The commands, or those about `word` with their parameters.
pub fn commands(window: &mut Window, word: Option<&str>) -> Result<String, String> {
    let ask = word.map_or_else(|| json!({}), |word| json!({ "filter": word }));
    let found = window.call("engine.commands", ask)?;
    let mut text = String::new();
    for command in found.as_array().into_iter().flatten() {
        let id = command["id"].as_str().unwrap_or_default();
        let _ = write!(text, "{id}  {}", command["label"].as_str().unwrap_or_default());
        if word.is_some()
            && let Some(params) = command["params"].as_str().filter(|p| !p.is_empty())
        {
            let short: String = params.chars().take(MAX_LINE).collect();
            let _ = write!(text, "  {short}{}", if short.len() < params.len() { "… (`do <command> --help` for the rest)" } else { "" });
        }
        text.push('\n');
    }
    if text.is_empty() {
        return Err("no command is about that: `vectorcraft commands` lists them all".into());
    }
    Ok(text)
}
