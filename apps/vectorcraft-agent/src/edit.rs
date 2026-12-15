//! What the agent does to the drawing: each command is one step of the window's undo history.

use serde_json::{Map, Value, json};

use crate::args::{self, Args};
use crate::window::Window;
use crate::{absolute, ids, list, pretty, show};

/// What `set` changes.
const SET_KEYS: [&str; 10] = ["fill", "stroke", "strokeWidth", "opacity", "name", "text", "x", "y", "width", "height"];

pub fn new_document(mut args: Args) -> Result<String, String> {
    let mut ask = Map::new();
    while let Some(word) = args.next_if_any() {
        match word.split_once(['x', 'X']).and_then(|(w, h)| Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?))) {
            Some((width, height)) if !ask.contains_key("width") => {
                ask.insert("width".into(), json!(width));
                ask.insert("height".into(), json!(height));
            }
            _ if !ask.contains_key("name") => {
                ask.insert("name".into(), json!(word));
            }
            _ => return Err(format!("{word:?} is one argument too many (put a name with spaces in quotes)")),
        }
    }
    args.finish()?;
    Window::connect()?.run("file.new", Value::Object(ask))?;
    Ok("a new document is in front".into())
}

/// The arguments of `tool` from `key=value` words, refusing a key the tool does not take.
fn tool_args(args: &mut Args, tool: &str, extra: &[&str]) -> Result<Map<String, Value>, String> {
    let definitions = vectorcraft_mcp::tool_definitions();
    let properties = definitions
        .iter()
        .find(|t| t["name"] == tool)
        .and_then(|t| t["inputSchema"]["properties"].as_object())
        .ok_or_else(|| format!("no tool {tool}"))?;
    let mut ask = Map::new();
    while let Some(given) = args.next_if_any() {
        let (key, value) = args::pair(&given)?;
        let property = properties.get(key).filter(|_| !extra.contains(&key)).ok_or_else(|| {
            let known: Vec<&str> = properties.keys().map(String::as_str).filter(|k| !extra.contains(k)).collect();
            format!("no such setting {key:?}: {}", known.join(", "))
        })?;
        ask.insert(key.into(), args::typed(property, value));
    }
    args.finish()?;
    Ok(ask)
}

pub fn draw(mut args: Args) -> Result<String, String> {
    let shape = args.next("a shape: rect, ellipse, polygon, star, line or path")?;
    let (tool, ask) = if shape == "path" {
        ("draw_path", tool_args(&mut args, "draw_path", &[])?)
    } else {
        let mut ask = tool_args(&mut args, "draw_shape", &["shape"])?;
        ask.insert("shape".into(), json!(if shape == "rect" { "rectangle" } else { &shape }));
        ("draw_shape", ask)
    };
    let content = Window::connect()?.tool(tool, &Value::Object(ask))?;
    show(&content, None)
}

pub fn text(mut args: Args) -> Result<String, String> {
    let place = "where the text goes: x y";
    let number = |word: String| word.parse::<f64>().map_err(|_| format!("{word:?} is not a number: `vectorcraft text <x> <y> <text>`"));
    let x = number(args.next(place)?)?;
    let y = number(args.next(place)?)?;
    let words = args.next("the text")?;
    let mut ask = tool_args(&mut args, "add_text", &["x", "y", "text"])?;
    ask.insert("x".into(), json!(x));
    ask.insert("y".into(), json!(y));
    ask.insert("text".into(), json!(words));
    let content = Window::connect()?.tool("add_text", &Value::Object(ask))?;
    show(&content, None)
}

pub fn set(mut args: Args) -> Result<String, String> {
    let which = ids(&args.next("the ids to change")?)?;
    let mut given = Map::new();
    while let Some(word) = args.next_if_any() {
        let (key, value) = args::pair(&word)?;
        if !SET_KEYS.contains(&key) {
            return Err(format!("no such setting {key:?}: {}", SET_KEYS.join(", ")));
        }
        given.insert(key.into(), args::loose(key, value));
    }
    args.finish()?;
    if given.is_empty() {
        return Err(format!("say what to change: {}", SET_KEYS.join(", ")));
    }
    let steps = set_steps(&which, &given);
    Window::connect()?.run("command.batch", json!({ "label": "Agent Edit", "commands": steps }))?;
    Ok(format!("changed {}", list(&which)))
}

/// The commands that make `given` true of objects `ids`.
fn set_steps(ids: &[u64], given: &Map<String, Value>) -> Vec<Value> {
    let mut steps = Vec::new();
    let mut add = |command: &str, params: Value| steps.push(json!({ "command": command, "params": params }));
    for (key, command) in [("fill", "paint.setFill"), ("stroke", "paint.setStroke")] {
        if let Some(value) = given.get(key) {
            let mut params = match value {
                Value::String(s) if s.eq_ignore_ascii_case("none") => json!({ "none": true }),
                Value::Object(paint) if ["color", "none", "swatch", "gradient"].iter().any(|k| paint.contains_key(*k)) => value.clone(),
                _ => json!({ "color": value }),
            };
            params["ids"] = json!(ids);
            params["item"] = Value::Null;
            add(command, params);
        }
    }
    if let Some(weight) = given.get("strokeWidth") {
        add("stroke.set", json!({ "ids": ids, "weight": weight, "item": null }));
    }
    let props: Map<String, Value> =
        given.iter().filter(|(k, _)| matches!(k.as_str(), "name" | "opacity")).map(|(k, v)| (k.clone(), v.clone())).collect();
    if !props.is_empty() {
        let mut props = Value::Object(props);
        props["ids"] = json!(ids);
        add("object.setProps", props);
    }
    if let Some(text) = given.get("text") {
        add("text.setText", json!({ "ids": ids, "text": text }));
    }
    let bounds: Map<String, Value> =
        given.iter().filter(|(k, _)| matches!(k.as_str(), "x" | "y" | "width" | "height")).map(|(k, v)| (k.clone(), v.clone())).collect();
    if !bounds.is_empty() {
        add("select.set", json!({ "ids": ids }));
        add("object.setBounds", Value::Object(bounds));
    }
    steps
}

pub fn transform(mut args: Args) -> Result<String, String> {
    let which = ids(&args.next("the ids to transform")?)?;
    let mut ask = tool_args(&mut args, "transform", &["ids"])?;
    ask.insert("ids".into(), json!(which));
    let content = Window::connect()?.tool("transform", &Value::Object(ask))?;
    show(&content, None)
}

pub fn align(mut args: Args) -> Result<String, String> {
    let which = ids(&args.next("the ids to align")?)?;
    let edge = args.next("left, center, right, top, middle or bottom")?;
    let to = args.option("to");
    args.finish()?;
    let mut params = match edge.as_str() {
        "left" | "center" | "right" => json!({ "horizontal": edge }),
        "top" | "bottom" => json!({ "vertical": edge }),
        "middle" => json!({ "vertical": "center" }),
        _ => return Err(format!("{edge:?} is not left, center, right, top, middle or bottom")),
    };
    match to.as_deref() {
        // One object has nothing but the artboard to line up with.
        None if which.len() == 1 => params["to"] = json!("artboard"),
        None => params["to"] = json!("selection"),
        Some(to @ ("artboard" | "selection")) => params["to"] = json!(to),
        Some(other) => return Err(format!("--to is artboard or selection, not {other:?}")),
    }
    on_selection(&mut Window::connect()?, &which, "Align", "object.align", params)
}

/// Selects `ids` and runs `command` on them, as one step.
pub fn on_selection(window: &mut Window, ids: &[u64], label: &str, command: &str, params: Value) -> Result<String, String> {
    let steps = json!([{ "command": "select.set", "params": { "ids": ids } }, { "command": command, "params": params }]);
    let reply = window.run("command.batch", json!({ "label": label, "commands": steps }))?;
    Ok(pretty(&reply["results"][1]))
}

pub fn order(mut args: Args) -> Result<String, String> {
    let which = ids(&args.next("the ids to reorder")?)?;
    let to = args.next("front, forward, backward or back")?;
    args.finish()?;
    let command = match to.as_str() {
        "front" => "object.arrange.bringToFront",
        "forward" => "object.arrange.bringForward",
        "backward" => "object.arrange.sendBackward",
        "back" => "object.arrange.sendToBack",
        _ => return Err(format!("{to:?} is not front, forward, backward or back")),
    };
    Window::connect()?.run(command, json!({ "ids": which }))?;
    Ok(format!("moved {} {to}", list(&which)))
}

/// Undo or Redo, saying which change it was: the last of `history` or the first of `redo`.
pub fn step(window: &mut Window, command: &str, stack: &str, done: &str) -> Result<String, String> {
    let document = window.call("document.inspect", json!({ "depth": 0 }))?;
    let steps = document[stack].as_array();
    let next = if stack == "redo" { steps.and_then(|s| s.first()) } else { steps.and_then(|s| s.last()) };
    let Some(label) = next.and_then(Value::as_str) else {
        return Err(if stack == "redo" { "there is nothing to redo".into() } else { "there is nothing to undo".into() });
    };
    window.run(command, json!({}))?;
    Ok(format!("{done}: {label}"))
}

pub fn run_command(mut args: Args) -> Result<String, String> {
    let id = args.next("a command: see `vectorcraft commands`")?;
    let mut window = Window::connect()?;
    if args.help {
        let found = window.call("engine.commands", json!({ "filter": id }))?;
        let command = found.as_array().into_iter().flatten().find(|c| c["id"] == json!(id));
        return command.map(pretty).ok_or_else(|| format!("no command {id:?}: see `vectorcraft commands`"));
    }
    let mut params = Map::new();
    while let Some(given) = args.next_if_any() {
        match args::pair(&given) {
            Ok((key, value)) if !given.starts_with('{') => {
                params.insert(key.into(), args::loose(key, value));
            }
            _ => match serde_json::from_str(&given) {
                Ok(Value::Object(object)) => params.extend(object),
                _ => return Err(format!("{given:?} is neither key=value nor a JSON object")),
            },
        }
    }
    args.finish()?;
    absolute_paths(&mut params)?;
    Ok(pretty(&window.run(&id, Value::Object(params))?))
}

/// Makes the files among a command's parameters whole.
fn absolute_paths(params: &mut Map<String, Value>) -> Result<(), String> {
    for (key, value) in params {
        match (key.as_str(), value) {
            ("path", Value::String(path)) => *path = absolute(path)?,
            ("paths" | "files", Value::Array(paths)) => {
                for path in paths {
                    if let Value::String(path) = path {
                        *path = absolute(path)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn set_paints_the_named_objects_and_selects_them_only_to_move_them() {
        let steps = set_steps(&[4], &object(json!({ "fill": "none", "stroke": "#000000" })));
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0]["params"], json!({ "none": true, "ids": [4], "item": null }));
        assert_eq!(steps[1]["params"]["color"], "#000000");
        let steps = set_steps(&[4], &object(json!({ "x": 10 })));
        assert_eq!(steps[0]["command"], "select.set");
        assert_eq!(steps[1], json!({ "command": "object.setBounds", "params": { "x": 10 } }));
    }

    #[test]
    fn a_setting_the_tool_does_not_take_is_refused_by_name() {
        let mut args = Args::parse(["x=1", "colour=red"].into_iter().map(String::from)).unwrap();
        let refused = tool_args(&mut args, "draw_shape", &["shape"]).unwrap_err();
        assert!(refused.contains("colour") && refused.contains("fill"), "{refused}");
    }
}
