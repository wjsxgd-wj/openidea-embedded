//! GDB/MI output parser and JSON notification mappers (moved from debug.rs).

use serde_json::{json, Map, Value};

pub(super) fn mi_string(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len() + 2);
    escaped.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            other => escaped.push(other),
        }
    }
    escaped.push('"');
    escaped
}

pub(super) fn map_stack(fields: &Value) -> Vec<Value> {
    let list = fields["stack"].as_array().cloned().unwrap_or_default();
    list.iter()
        .filter_map(|item| {
            let frame = item.get("frame").unwrap_or(item);
            Some(json!({
                "level": frame["level"].as_str().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0),
                "func": frame["func"].as_str().unwrap_or("??"),
                "file": frame["file"].as_str().unwrap_or(""),
                "fullname": frame["fullname"].as_str().unwrap_or(""),
                "line": frame["line"].as_str().and_then(|v| v.parse::<u32>().ok()),
                "addr": frame["addr"].as_str().unwrap_or(""),
            }))
        })
        .collect()
}

pub(super) fn map_variables(fields: &Value) -> Vec<Value> {
    let list = fields["variables"].as_array().cloned().unwrap_or_default();
    list.iter()
        .filter_map(|item| {
            let name = item.get("name").and_then(Value::as_str)?;
            Some(json!({
                "name": name,
                "value": item.get("value").and_then(Value::as_str).unwrap_or(""),
                "type": item.get("type").and_then(Value::as_str).unwrap_or(""),
            }))
        })
        .collect()
}

#[cfg(test)]
pub(super) fn map_registers(fields: &Value) -> Vec<Value> {
    map_registers_with_names(fields, &[])
}

pub(super) fn map_registers_with_names(fields: &Value, names: &[String]) -> Vec<Value> {
    let list = fields["register-values"].as_array().cloned().unwrap_or_default();
    list.iter()
        .filter_map(|item| {
            let number = item.get("number").and_then(Value::as_str).unwrap_or("");
            let value = item.get("value").and_then(Value::as_str).unwrap_or("");
            let mut register = json!({ "number": number, "value": value });
            if let Ok(index) = number.parse::<usize>()
                && let Some(name) = names.get(index).map(String::as_str).filter(|name| !name.is_empty())
            {
                register["name"] = json!(name);
            }
            Some(register)
        })
        .collect()
}

pub(super) fn map_breakpoints(fields: &Value) -> Vec<Value> {
    let table = &fields["BreakpointTable"];
    let rows = table["body"].as_array().cloned().unwrap_or_default();
    rows.iter()
        .filter_map(|row| {
            let bkpt = row.get("bkpt").unwrap_or(row);
            Some(json!({
                "number": bkpt["number"].as_str().unwrap_or(""),
                "type": bkpt["type"].as_str().unwrap_or(""),
                "enabled": bkpt["enabled"].as_str().unwrap_or("n") == "y",
                "func": bkpt["func"].as_str().unwrap_or(""),
                "file": bkpt["file"].as_str().unwrap_or(""),
                "fullname": bkpt["fullname"].as_str().or_else(|| bkpt["file"].as_str()).unwrap_or(""),
                "line": bkpt["line"].as_str().and_then(|v| v.parse::<u32>().ok()),
                "addr": bkpt["addr"].as_str().unwrap_or(""),
                "condition": bkpt["cond"].as_str().unwrap_or(""),
                "location": match (bkpt["file"].as_str(), bkpt["line"].as_str()) {
                    (Some(file), Some(line)) => format!("{file}:{line}"),
                    _ => bkpt["func"].as_str().unwrap_or("").to_string(),
                },
            }))
        })
        .collect()
}

pub(super) fn map_memory(fields: &Value) -> Value {
    let entry = fields["memory"].as_array().and_then(|items| items.first());
    let contents = entry.and_then(|item| item["contents"].as_str()).unwrap_or("").to_string();
    let begin = entry.and_then(|item| item["begin"].as_str()).unwrap_or("").to_string();
    let byte_count = if contents.len() % 2 == 0 && contents.chars().all(|ch| ch.is_ascii_hexdigit()) {
        contents.len() / 2
    } else {
        0
    };
    json!({ "begin": begin, "contents": contents, "length": byte_count })
}

pub(super) fn map_disassembly(fields: &Value) -> Vec<Value> {
    let list = fields["asm_insns"].as_array().cloned().unwrap_or_default();
    list.iter()
        .filter_map(|item| {
            let address = item["address"].as_str().or_else(|| item["addr"].as_str())?;
            let func = item["func-name"]
                .as_str()
                .or_else(|| item["func"].as_str())
                .unwrap_or("")
                .to_string();
            let offset = item["offset"].as_str().unwrap_or("").to_string();
            let instruction = item["instruction"].as_str().unwrap_or("").to_string();
            let source = item["line"].as_str().unwrap_or("").to_string();
            Some(json!({
                "address": address,
                "func": func,
                "offset": offset,
                "instruction": instruction,
                "source": source,
            }))
        })
        .collect()
}

// ---------------------------------------------------------------------------
// GDB/MI output parser
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct MiRecord {
    pub token: Option<u32>,
    pub kind: char,
    pub class: String,
    pub fields: Value,
    pub text: String,
}

/// Parses one line of GDB/MI output. Returns `None` for lines that are not MI
/// records (for example the `(gdb)` prompt).
pub fn parse_mi_line(line: &str) -> Option<MiRecord> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.is_empty() || line.starts_with("(gdb)") {
        return None;
    }
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0usize;
    while i < chars.len() && chars[i].is_ascii_digit() {
        i += 1;
    }
    let token = if i > 0 && i < chars.len() && matches!(chars[i], '^' | '*' | '+' | '=' | '~' | '@' | '&') {
        line[..i].parse::<u32>().ok()
    } else {
        i = 0;
        None
    };
    let kind = *chars.get(i)?;
    if !matches!(kind, '^' | '*' | '+' | '=' | '~' | '@' | '&') {
        return None;
    }
    i += 1;
    if matches!(kind, '~' | '@' | '&') {
        let text = if chars.get(i) == Some(&'"') {
            parse_mi_string(&chars, &mut i)
        } else {
            chars[i..].iter().collect::<String>()
        };
        return Some(MiRecord { token, kind, class: String::new(), fields: Value::Null, text });
    }
    let mut class = String::new();
    while i < chars.len() && chars[i] != ',' {
        class.push(chars[i]);
        i += 1;
    }
    let mut fields = Value::Object(Map::new());
    if i < chars.len() && chars[i] == ',' {
        i += 1;
        fields = parse_fields(&chars, &mut i);
    }
    Some(MiRecord { token, kind, class, fields, text: String::new() })
}

fn parse_fields(c: &[char], i: &mut usize) -> Value {
    let mut map = Map::new();
    while *i < c.len() {
        while *i < c.len() && c[*i] == ',' {
            *i += 1;
        }
        if *i >= c.len() || matches!(c[*i], '}' | ']') {
            break;
        }
        let Some(key) = parse_key(c, i) else { break };
        if c.get(*i) == Some(&'=') {
            *i += 1;
            let value = parse_value(c, i);
            map.insert(key, value);
        } else {
            // Bare word without '=': keep it as a key with a null value.
            map.insert(key, Value::Null);
        }
        if c.get(*i) == Some(&',') {
            *i += 1;
        }
    }
    Value::Object(map)
}

fn parse_key(c: &[char], i: &mut usize) -> Option<String> {
    let start = *i;
    while *i < c.len() && !matches!(c[*i], '=' | ',' | '}' | ']' | '{' | '[' | '"') {
        *i += 1;
    }
    if *i == start {
        return None;
    }
    Some(c[start..*i].iter().collect())
}

fn parse_value(c: &[char], i: &mut usize) -> Value {
    match c.get(*i) {
        Some('"') => Value::String(parse_mi_string(c, i)),
        Some('{') => {
            *i += 1;
            let value = parse_fields(c, i);
            if c.get(*i) == Some(&'}') {
                *i += 1;
            }
            value
        }
        Some('[') => {
            *i += 1;
            let mut items = Vec::new();
            while *i < c.len() {
                while *i < c.len() && c[*i] == ',' {
                    *i += 1;
                }
                if *i >= c.len() {
                    break;
                }
                if c[*i] == ']' {
                    *i += 1;
                    break;
                }
                items.push(parse_list_item(c, i));
            }
            Value::Array(items)
        }
        _ => {
            let mut text = String::new();
            while *i < c.len() && !matches!(c[*i], ',' | ']' | '}') {
                text.push(c[*i]);
                *i += 1;
            }
            Value::String(text.trim().to_string())
        }
    }
}

/// A list item is either a plain value or a `key=value` pair (MI writes lists
/// of tuples as `[frame={...},frame={...}]`).
fn parse_list_item(c: &[char], i: &mut usize) -> Value {
    if matches!(c.get(*i), Some('"') | Some('{') | Some('[')) {
        return parse_value(c, i);
    }
    let start = *i;
    while *i < c.len() && !matches!(c[*i], '=' | ',' | ']' | '}' | '{' | '[' | '"') {
        *i += 1;
    }
    let word: String = c[start..*i].iter().collect();
    if c.get(*i) == Some(&'=') {
        *i += 1;
        let value = parse_value(c, i);
        let mut map = Map::new();
        map.insert(word, value);
        Value::Object(map)
    } else {
        Value::String(word.trim().to_string())
    }
}

fn parse_mi_string(c: &[char], i: &mut usize) -> String {
    // *i points at the opening quote.
    *i += 1;
    let mut out = String::new();
    while *i < c.len() {
        let ch = c[*i];
        *i += 1;
        match ch {
            '"' => break,
            '\\' if *i < c.len() => {
                let esc = c[*i];
                *i += 1;
                match esc {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    'a' => out.push('\u{07}'),
                    'b' => out.push('\u{08}'),
                    'f' => out.push('\u{0c}'),
                    'v' => out.push('\u{0b}'),
                    'e' => out.push('\u{1b}'),
                    '0'..='7' => {
                        let mut value = esc.to_digit(8).unwrap_or(0);
                        let mut count = 0;
                        while count < 2 && *i < c.len() {
                            if let Some(digit) = c[*i].to_digit(8) {
                                value = value * 8 + digit;
                                *i += 1;
                                count += 1;
                            } else {
                                break;
                            }
                        }
                        if let Some(ch) = char::from_u32(value) {
                            out.push(ch);
                        }
                    }
                    other => out.push(other),
                }
            }
            other => out.push(other),
        }
    }
    out
}
