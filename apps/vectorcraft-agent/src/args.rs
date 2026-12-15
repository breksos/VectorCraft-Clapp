//! A command's arguments: words, `key=value` pairs and `--options`.

use std::collections::{HashMap, VecDeque};

use serde_json::{Value, json};

/// Options without a value.
const FLAGS: &[&str] = &["window", "replace"];
const OPTIONS: &[&str] = &["depth", "kind", "size", "artboard", "to"];

#[derive(Default)]
pub struct Args {
    words: VecDeque<String>,
    options: HashMap<String, String>,
    pub help: bool,
}

impl Args {
    pub fn parse(mut argv: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut args = Self::default();
        while let Some(arg) = argv.next() {
            if arg == "--" {
                args.words.extend(argv);
                break;
            }
            if matches!(arg.as_str(), "-h" | "--help") {
                args.help = true;
                continue;
            }
            let Some(option) = arg.strip_prefix("--") else {
                args.words.push_back(arg);
                continue;
            };
            let (name, value) = match option.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (option, None),
            };
            let value = if FLAGS.contains(&name) {
                String::new()
            } else if OPTIONS.contains(&name) {
                value.or_else(|| argv.next()).ok_or_else(|| format!("--{name} needs a value"))?
            } else {
                return Err(format!("unknown option --{name} (put `--` before text that starts with --)"));
            };
            args.options.insert(name.into(), value);
        }
        Ok(args)
    }

    /// The next word, which has to be there: `what` it is.
    pub fn next(&mut self, what: &str) -> Result<String, String> {
        self.next_if_any().ok_or_else(|| format!("missing {what}"))
    }

    pub fn next_if_any(&mut self) -> Option<String> {
        self.words.pop_front()
    }

    pub fn option(&mut self, name: &str) -> Option<String> {
        self.options.remove(name)
    }

    pub fn flag(&mut self, name: &str) -> bool {
        self.options.remove(name).is_some()
    }

    pub fn number(&mut self, name: &str) -> Result<Option<u64>, String> {
        self.option(name).map(|value| value.parse().map_err(|_| format!("--{name} {value:?} is not a number"))).transpose()
    }

    /// Nothing may be left over: an argument that does nothing is a mistake to hear about.
    pub fn finish(&self) -> Result<(), String> {
        if let Some(word) = self.words.front() {
            return Err(format!("{word:?} is one argument too many (put text with spaces in quotes)"));
        }
        match self.options.keys().next() {
            Some(name) => Err(format!("--{name} has no meaning here")),
            None => Ok(()),
        }
    }
}

/// `key=value`.
pub fn pair(given: &str) -> Result<(&str, &str), String> {
    given.split_once('=').filter(|(key, _)| !key.is_empty()).ok_or_else(|| format!("{given:?} is not key=value"))
}

/// A value without a schema to say its kind: text for what is always text, else JSON when it is that.
pub fn loose(key: &str, value: &str) -> Value {
    if matches!(key, "name" | "title" | "text" | "font" | "d" | "path") {
        return json!(value);
    }
    serde_json::from_str(value).unwrap_or_else(|_| json!(value))
}

/// `value` as the schema `property` wants it.
pub fn typed(property: &Value, value: &str) -> Value {
    if property["type"] == "string" {
        return json!(value);
    }
    serde_json::from_str(value).unwrap_or_else(|_| json!(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        Args::parse(args.iter().map(ToString::to_string))
    }

    #[test]
    fn options_may_stand_anywhere_and_leftovers_are_refused() {
        let mut args = parse(&["out.png", "--window", "more"]).unwrap();
        assert_eq!(args.next("a file"), Ok("out.png".into()));
        assert!(args.flag("window"));
        assert!(args.finish().is_err());
        assert!(parse(&["--colour", "red"]).is_err());
        assert!(parse(&["--size"]).is_err());
    }

    #[test]
    fn text_that_looks_like_a_number_stays_text() {
        assert_eq!(loose("name", "007"), json!("007"));
        assert_eq!(loose("width", "7"), json!(7));
        assert_eq!(loose("fill", "#ff0000"), json!("#ff0000"));
        assert_eq!(typed(&json!({ "type": "string" }), "12"), json!("12"));
    }
}
