use std::collections::BTreeMap;

use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonToolError {
    pub message: String,
    pub line: Option<usize>,
    pub column: Option<usize>,
}

impl From<serde_json::Error> for JsonToolError {
    fn from(err: serde_json::Error) -> Self {
        let line = Some(err.line());
        let column = Some(err.column());
        Self {
            message: format!("JSON 解析失败 (第 {} 行, 第 {} 列): {err}", err.line(), err.column()),
            line,
            column,
        }
    }
}

pub fn json_stats(input: &str) -> (usize, usize) {
    let chars = input.chars().count();
    let lines = if input.is_empty() {
        0
    } else {
        input.lines().count().max(1)
    };
    (chars, lines)
}

pub fn format_json(input: &str, indent: usize) -> Result<String, JsonToolError> {
    let cleaned = input.trim();
    if cleaned.is_empty() {
        return Ok(String::new());
    }
    let val: Value = serde_json::from_str(cleaned)?;
    if indent == 2 {
        serde_json::to_string_pretty(&val).map_err(|e| e.into())
    } else {
        let pad = " ".repeat(indent.clamp(1, 8));
        let mut buf = Vec::new();
        let fmt = serde_json::ser::PrettyFormatter::with_indent(pad.as_bytes());
        let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
        serde::Serialize::serialize(&val, &mut ser).map_err(JsonToolError::from)?;
        String::from_utf8(buf).map_err(|e| JsonToolError {
            message: e.to_string(),
            line: None,
            column: None,
        })
    }
}

pub fn minify_json(input: &str) -> Result<String, JsonToolError> {
    let cleaned = input.trim();
    if cleaned.is_empty() {
        return Ok(String::new());
    }
    let val: Value = serde_json::from_str(cleaned)?;
    serde_json::to_string(&val).map_err(|e| e.into())
}

pub fn sort_json_keys(input: &str) -> Result<String, JsonToolError> {
    let cleaned = input.trim();
    if cleaned.is_empty() {
        return Ok(String::new());
    }
    let val: Value = serde_json::from_str(cleaned)?;
    let sorted = sort_value(val);
    serde_json::to_string_pretty(&sorted).map_err(|e| e.into())
}

fn sort_value(val: Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut btree: BTreeMap<String, Value> = BTreeMap::new();
            for (k, v) in map {
                btree.insert(k, sort_value(v));
            }
            let mut out = Map::with_capacity(btree.len());
            for (k, v) in btree {
                out.insert(k, v);
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.into_iter().map(sort_value).collect()),
        other => other,
    }
}

/// 将任意 JSON / 文本转义为 JSON 字符串字面量内容（不含最外层引号，方便嵌入代码/参数）
pub fn escape_json_string(input: &str) -> String {
    let escaped = serde_json::to_string(input).unwrap_or_else(|_| format!("\"{input}\""));
    escaped
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(&escaped)
        .to_owned()
}

/// 去除转义：兼容带引号 `"{\"a\":1}"` 与裸转义 `{\"a\":1}`
pub fn unescape_json_string(input: &str) -> Result<String, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        return serde_json::from_str::<String>(trimmed)
            .map_err(|e| format!("去转义失败: {e}"));
    }
    let wrapped = format!("\"{trimmed}\"");
    serde_json::from_str::<String>(&wrapped).map_err(|e| {
        // 兜底：做常见字符替换
        if e.is_data() || e.is_syntax() {
            format!("去转义失败: {e}")
        } else {
            format!("去转义失败: {e}")
        }
    })
}

/// 去除 JSON 中的 `//` 行注释、`/* ... */` 块注释以及尾随逗号（安全跳过字符串字面量）。
pub fn strip_json_comments(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_str = false;
    let mut escape = false;

    while i < chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < chars.len() {
            if chars[i + 1] == '/' {
                i += 2;
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            if chars[i + 1] == '*' {
                i += 2;
                while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                    i += 1;
                }
                i = (i + 2).min(chars.len());
                continue;
            }
        }
        out.push(c);
        i += 1;
    }

    // 去除对象/数组末尾多余的逗号 `,}` / `,]`
    remove_trailing_commas(&out)
}

fn remove_trailing_commas(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut in_str = false;
    let mut escape = false;
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// 轻量 JSON 路径查询：支持 `.MenuNames`、`.data.items[0].name`、`items[1]`、`$.a.b`
pub fn query_json_path(input: &str, raw_query: &str) -> Result<String, String> {
    let query = raw_query.trim().trim_start_matches('$').trim();
    let val: Value = serde_json::from_str(input.trim())
        .map_err(|e| format!("JSON 无效: {e}"))?;
    if query.is_empty() || query == "." {
        return serde_json::to_string_pretty(&val).map_err(|e| e.to_string());
    }

    let segments = parse_path_segments(query)?;
    let mut cur: &Value = &val;
    for seg in segments {
        match seg {
            Segment::Key(k) => {
                cur = cur
                    .as_object()
                    .and_then(|m| m.get(&k))
                    .ok_or_else(|| format!("未找到字段: {k}"))?;
            }
            Segment::Index(idx) => {
                cur = cur
                    .as_array()
                    .and_then(|a| a.get(idx))
                    .ok_or_else(|| format!("数组索引越界: [{idx}]"))?;
            }
            Segment::Wildcard => {
                return Err("暂不支持复杂通配表达式，请使用具体字段名或下标，如 .items[0].name".into());
            }
        }
    }
    serde_json::to_string_pretty(cur).map_err(|e| e.to_string())
}

enum Segment {
    Key(String),
    Index(usize),
    Wildcard,
}

fn parse_path_segments(q: &str) -> Result<Vec<Segment>, String> {
    let chars: Vec<char> = q.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < chars.len() {
        while i < chars.len() && (chars[i] == '.' || chars[i].is_whitespace()) {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        if chars[i] == '[' {
            i += 1;
            let start = i;
            while i < chars.len() && chars[i] != ']' {
                i += 1;
            }
            if i >= chars.len() {
                return Err("缺少右方括号 ]".into());
            }
            let inner = chars[start..i].iter().collect::<String>().trim().to_string();
            i += 1;
            if inner == "*" {
                out.push(Segment::Wildcard);
            } else if (inner.starts_with('"') && inner.ends_with('"'))
                || (inner.starts_with('\'') && inner.ends_with('\''))
            {
                let key = inner[1..inner.len().saturating_sub(1)].to_string();
                out.push(Segment::Key(key));
            } else {
                let idx = inner
                    .parse::<usize>()
                    .map_err(|_| format!("无效数组索引: {inner}"))?;
                out.push(Segment::Index(idx));
            }
        } else {
            let start = i;
            while i < chars.len() && chars[i] != '.' && chars[i] != '[' {
                i += 1;
            }
            let key = chars[start..i].iter().collect::<String>().trim().to_string();
            if key == "*" {
                out.push(Segment::Wildcard);
            } else if !key.is_empty() {
                out.push(Segment::Key(key));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_minifies_sorts_and_queries() {
        let raw = r#"{"b":2,"a":{"z":1,"y":[10,20]}}"#;
        let pretty = format_json(raw, 2).unwrap();
        assert!(pretty.contains('\n'));
        assert_eq!(
            serde_json::from_str::<Value>(&minify_json(&pretty).unwrap()).unwrap(),
            serde_json::from_str::<Value>(raw).unwrap()
        );
        let sorted = sort_json_keys(raw).unwrap();
        assert!(sorted.find("\"a\"").unwrap() < sorted.find("\"b\"").unwrap());
        assert!(sorted.find("\"y\"").unwrap() < sorted.find("\"z\"").unwrap());
        assert_eq!(query_json_path(raw, ".a.y[1]").unwrap(), "20");
    }

    #[test]
    fn strips_comments_and_trailing_commas() {
        let raw = "{\n // comment\n \"a\": \"http://x/*y*/z\", /* block */ \"b\": 1,\n}";
        let stripped = strip_json_comments(raw);
        let v: Value = serde_json::from_str(&stripped).unwrap();
        assert_eq!(v["a"], "http://x/*y*/z");
        assert_eq!(v["b"], 1);
    }

    #[test]
    fn escapes_and_unescapes() {
        let orig = "{\"k\":\"v\\n\"}";
        let esc = escape_json_string(orig);
        let back = unescape_json_string(&esc).unwrap();
        assert_eq!(back, orig);
    }
}
