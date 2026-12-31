/// ANSI SGR 解析与 URL 切片，供原生 UI 直接按片段着色渲染。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AnsiStyle {
    pub fg: Option<(u8, u8, u8)>,
    pub bg: Option<(u8, u8, u8)>,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
}

impl AnsiStyle {
    pub fn is_plain(&self) -> bool {
        self.fg.is_none()
            && self.bg.is_none()
            && !self.bold
            && !self.dim
            && !self.italic
            && !self.underline
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnsiSegment {
    pub text: String,
    pub style: AnsiStyle,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineSeverity {
    Normal,
    Warning,
    Error,
}

#[derive(Debug, Clone)]
pub struct ParsedLine {
    pub plain: String,
    pub segments: Vec<AnsiSegment>,
    pub severity: LineSeverity,
}

pub fn parse_ansi_line(stream: &str, raw: &str) -> ParsedLine {
    let mut raw_segs: Vec<(String, AnsiStyle)> = Vec::new();
    let mut plain = String::with_capacity(raw.len());
    let mut style = AnsiStyle::default();
    let mut buf = String::new();

    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b {
            if i + 1 < bytes.len() && bytes[i + 1] == b'[' {
                // CSI
                let mut j = i + 2;
                while j < bytes.len() && (0x20..=0x3f).contains(&bytes[j]) {
                    j += 1;
                }
                if j < bytes.len() && (0x40..=0x7e).contains(&bytes[j]) {
                    if bytes[j] == b'm' {
                        if !buf.is_empty() {
                            raw_segs.push((std::mem::take(&mut buf), style));
                        }
                        let params = &raw[i + 2..j];
                        apply_sgr(&mut style, params);
                    }
                    i = j + 1;
                    continue;
                }
            } else if i + 1 < bytes.len() && bytes[i + 1] == b']' {
                // OSC
                let mut j = i + 2;
                while j < bytes.len() {
                    if bytes[j] == 0x07 {
                        j += 1;
                        break;
                    }
                    if bytes[j] == 0x1b && j + 1 < bytes.len() && bytes[j + 1] == b'\\' {
                        j += 2;
                        break;
                    }
                    j += 1;
                }
                i = j;
                continue;
            }
        }
        let ch = raw[i..].chars().next().unwrap();
        buf.push(ch);
        plain.push(ch);
        i += ch.len_utf8();
    }
    if !buf.is_empty() {
        raw_segs.push((buf, style));
    }

    let severity = classify_line(stream, &plain);
    let segments = split_urls(raw_segs);
    ParsedLine {
        plain,
        segments,
        severity,
    }
}

fn classify_line(stream: &str, plain: &str) -> LineSeverity {
    let lower = plain.to_ascii_lowercase();
    let no_err = lower.contains("0 errors")
        || lower.contains("0 error(s)")
        || lower.contains("no errors")
        || lower.contains("without error");
    if !no_err && contains_word_any(&lower, &["error", "err", "fatal", "panic", "exception"]) {
        return LineSeverity::Error;
    }
    if stream == "err" || contains_word_any(&lower, &["warn", "warning"]) {
        return LineSeverity::Warning;
    }
    LineSeverity::Normal
}

fn contains_word_any(haystack: &str, words: &[&str]) -> bool {
    let bytes = haystack.as_bytes();
    for word in words {
        let mut start = 0;
        while let Some(rel) = haystack[start..].find(word) {
            let pos = start + rel;
            let left_ok = pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric();
            let end = pos + word.len();
            let right_ok = end == bytes.len()
                || !bytes[end].is_ascii_alphanumeric()
                || bytes[end] == b':';
            if left_ok && right_ok {
                return true;
            }
            start = pos + 1;
        }
    }
    false
}

fn split_urls(raw_segs: Vec<(String, AnsiStyle)>) -> Vec<AnsiSegment> {
    let mut out = Vec::with_capacity(raw_segs.len());
    for (text, style) in raw_segs {
        if !(text.contains("http://")
            || text.contains("https://")
            || text.contains("localhost:")
            || text.contains("127.0.0.1:"))
        {
            out.push(AnsiSegment {
                text,
                style,
                url: None,
            });
            continue;
        }

        let mut cursor = 0;
        while cursor < text.len() {
            let next_hit = ["https://", "http://", "localhost:", "127.0.0.1:"]
                .iter()
                .filter_map(|pat| text[cursor..].find(pat).map(|pos| (cursor + pos, *pat)))
                .min_by_key(|(pos, _)| *pos);

            let Some((start, pat)) = next_hit else {
                out.push(AnsiSegment {
                    text: text[cursor..].to_owned(),
                    style,
                    url: None,
                });
                break;
            };

            if start > cursor {
                out.push(AnsiSegment {
                    text: text[cursor..start].to_owned(),
                    style,
                    url: None,
                });
            }

            let mut end = start + pat.len();
            while end < text.len() {
                let ch = text[end..].chars().next().unwrap();
                if ch.is_whitespace() || matches!(ch, '"' | '\'' | '`' | '<' | '>') {
                    break;
                }
                end += ch.len_utf8();
            }
            let mut raw_url = &text[start..end];
            while let Some(last) = raw_url.chars().next_back() {
                if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | ']') {
                    raw_url = &raw_url[..raw_url.len() - last.len_utf8()];
                } else if last == ')' {
                    let opens = raw_url.matches('(').count();
                    let closes = raw_url.matches(')').count();
                    if opens >= closes {
                        break;
                    }
                    raw_url = &raw_url[..raw_url.len() - 1];
                } else {
                    break;
                }
            }
            if raw_url.is_empty() {
                out.push(AnsiSegment {
                    text: text[start..end].to_owned(),
                    style,
                    url: None,
                });
                cursor = end;
            } else {
                let href = if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
                    raw_url.to_owned()
                } else {
                    format!("http://{raw_url}")
                };
                out.push(AnsiSegment {
                    text: raw_url.to_owned(),
                    style,
                    url: Some(href),
                });
                cursor = start + raw_url.len();
            }
        }
    }
    out
}

fn apply_sgr(style: &mut AnsiStyle, params: &str) {
    if params.is_empty() {
        *style = AnsiStyle::default();
        return;
    }
    let codes: Vec<u16> = params
        .split(';')
        .map(|s| s.parse::<u16>().unwrap_or(0))
        .collect();
    let mut idx = 0;
    while idx < codes.len() {
        match codes[idx] {
            0 => *style = AnsiStyle::default(),
            1 => style.bold = true,
            2 => style.dim = true,
            3 => style.italic = true,
            4 => style.underline = true,
            22 => {
                style.bold = false;
                style.dim = false;
            }
            23 => style.italic = false,
            24 => style.underline = false,
            39 => style.fg = None,
            49 => style.bg = None,
            c @ 30..=37 => style.fg = Some(ansi16(c - 30, false)),
            c @ 90..=97 => style.fg = Some(ansi16(c - 90, true)),
            c @ 40..=47 => style.bg = Some(ansi16(c - 40, false)),
            c @ 100..=107 => style.bg = Some(ansi16(c - 100, true)),
            38 | 48 => {
                let is_fg = codes[idx] == 38;
                if idx + 2 < codes.len() && codes[idx + 1] == 5 {
                    let color = ansi256(codes[idx + 2] as u8);
                    if is_fg {
                        style.fg = Some(color);
                    } else {
                        style.bg = Some(color);
                    }
                    idx += 2;
                } else if idx + 4 < codes.len() && codes[idx + 1] == 2 {
                    let color = (
                        codes[idx + 2].min(255) as u8,
                        codes[idx + 3].min(255) as u8,
                        codes[idx + 4].min(255) as u8,
                    );
                    if is_fg {
                        style.fg = Some(color);
                    } else {
                        style.bg = Some(color);
                    }
                    idx += 4;
                }
            }
            _ => {}
        }
        idx += 1;
    }
}

/// Nord 调色风格兼容的 16 色表，保证深浅底色可读性。
fn ansi16(idx: u16, bright: bool) -> (u8, u8, u8) {
    match (idx, bright) {
        (0, false) => (76, 86, 106),
        (1, false) => (191, 97, 106),
        (2, false) => (163, 190, 140),
        (3, false) => (235, 203, 139),
        (4, false) => (129, 161, 193),
        (5, false) => (180, 142, 173),
        (6, false) => (136, 192, 208),
        (7, false) => (216, 222, 233),
        (0, true) => (108, 120, 145),
        (1, true) => (220, 135, 142),
        (2, true) => (183, 212, 160),
        (3, true) => (244, 216, 158),
        (4, true) => (154, 186, 218),
        (5, true) => (202, 168, 196),
        (6, true) => (158, 214, 228),
        (7, true) => (236, 239, 244),
        _ => (216, 222, 233),
    }
}

fn ansi256(n: u8) -> (u8, u8, u8) {
    if n < 8 {
        return ansi16(n as u16, false);
    }
    if n < 16 {
        return ansi16((n - 8) as u16, true);
    }
    if n < 232 {
        let v = n - 16;
        let r = v / 36;
        let g = (v % 36) / 6;
        let b = v % 6;
        let step = |c: u8| if c == 0 { 0 } else { 55 + c * 40 };
        return (step(r), step(g), step(b));
    }
    let gray = 8 + (n - 232) * 10;
    (gray, gray, gray)
}
