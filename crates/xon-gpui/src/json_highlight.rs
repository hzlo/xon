use std::{ops::Range, rc::Rc};

use gpui_kit::{
    Context, HighlightStyle, Hsla, SharedString, Window,
    component::input::{
        EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter,
        InputHighlighterFactory, Rope,
    },
    rgb,
};

#[derive(Clone, Copy)]
struct JsonPalette {
    key: Hsla,
    string: Hsla,
    number: Hsla,
    keyword: Hsla,
    punctuation: Hsla,
    comment: Hsla,
}

impl JsonPalette {
    fn for_mode(dark: bool) -> Self {
        if dark {
            Self {
                key: rgb(0xE06C75).into(),         // 柔和玫瑰红（键名）
                string: rgb(0x98C379).into(),      // 鼠尾草绿（字符串值）
                number: rgb(0xD19A66).into(),      // 琥珀橙（数字）
                keyword: rgb(0x56B6C2).into(),     // 青蓝（true/false/null）
                punctuation: rgb(0x949AA6).into(), // 淡灰（{}[],:）
                comment: rgb(0x686E7A).into(),     // 注释灰
            }
        } else {
            Self {
                key: rgb(0xA31515).into(),
                string: rgb(0x0451A5).into(),
                number: rgb(0x098658).into(),
                keyword: rgb(0xAF00DB).into(),
                punctuation: rgb(0x6B7280).into(),
                comment: rgb(0x6A9955).into(),
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokKind {
    Key,
    String,
    Number,
    Keyword,
    Punctuation,
    Comment,
}

struct JsonHighlighter {
    dark: bool,
    tokens: Vec<(Range<usize>, TokKind)>,
}

impl JsonHighlighter {
    fn new(dark: bool) -> Self {
        Self {
            dark,
            tokens: Vec::new(),
        }
    }

    fn retokenize(&mut self, text: &str) {
        self.tokens = tokenize_json(text);
    }
}

impl InputHighlighter for JsonHighlighter {
    fn language(&self) -> SharedString {
        "json".into()
    }

    fn update(
        &mut self,
        _edit: Option<InputEdit>,
        text: &Rope,
        _folding: bool,
        _window: &mut Window,
        _cx: &mut Context<EditorState>,
    ) {
        let s = text.to_string();
        self.retokenize(&s);
    }

    fn styles(
        &self,
        range: &Range<usize>,
        _resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let palette = JsonPalette::for_mode(self.dark);
        let mut out: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
        let mut cursor = range.start;

        // 二分定位到第一个可能与 range 重叠的 token
        let first = self
            .tokens
            .partition_point(|(tok_range, _)| tok_range.end <= range.start);

        for (tok_range, kind) in &self.tokens[first..] {
            if tok_range.start >= range.end {
                break;
            }
            let s = tok_range.start.max(range.start);
            let e = tok_range.end.min(range.end);
            if s > cursor {
                out.push((cursor..s, HighlightStyle::default()));
            }
            if e > s {
                let color = match kind {
                    TokKind::Key => palette.key,
                    TokKind::String => palette.string,
                    TokKind::Number => palette.number,
                    TokKind::Keyword => palette.keyword,
                    TokKind::Punctuation => palette.punctuation,
                    TokKind::Comment => palette.comment,
                };
                out.push((
                    s..e,
                    HighlightStyle {
                        color: Some(color),
                        ..Default::default()
                    },
                ));
                cursor = e;
            }
        }

        if cursor < range.end {
            out.push((cursor..range.end, HighlightStyle::default()));
        }
        out
    }

    fn fold_ranges(&self, text: &Rope) -> Vec<FoldRange> {
        compute_json_fold_ranges(&text.to_string())
    }
}

/// 扫描 JSON/JSONC 中跨多行的 `{...}` 与 `[...]` 区间，用于 Editor 结构化折叠。
fn compute_json_fold_ranges(text: &str) -> Vec<FoldRange> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut line = 0usize;
    let mut stack: Vec<(u8, usize)> = Vec::new();
    let mut ranges: Vec<FoldRange> = Vec::new();

    while i < len {
        let b = bytes[i];
        if b == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if b == b'"' {
            i += 1;
            let mut esc = false;
            while i < len {
                let c = bytes[i];
                if c == b'\n' {
                    line += 1;
                }
                if esc {
                    esc = false;
                } else if c == b'\\' {
                    esc = true;
                } else if c == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < len {
            if bytes[i + 1] == b'/' {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    if bytes[i] == b'\n' {
                        line += 1;
                    }
                    i += 1;
                }
                i = (i + 2).min(len);
                continue;
            }
        }
        if b == b'{' || b == b'[' {
            stack.push((b, line));
            i += 1;
            continue;
        }
        if b == b'}' || b == b']' {
            let expected = if b == b'}' { b'{' } else { b'[' };
            if let Some(pos) = stack.iter().rposition(|(open, _)| *open == expected) {
                let (_, start_line) = stack.remove(pos);
                if line > start_line {
                    ranges.push(FoldRange::new(start_line, line));
                }
            }
            i += 1;
            continue;
        }
        i += 1;
    }

    ranges.sort_by_key(|r| (r.start_line, std::cmp::Reverse(r.end_line)));
    // 同一起始行仅保留最外层折叠区间，避免 gutter 折叠标记重叠
    ranges.dedup_by_key(|r| r.start_line);
    ranges
}

pub fn json_highlighter_factory(dark: bool) -> InputHighlighterFactory {
    Rc::new(move |lang: &str| {
        if lang.eq_ignore_ascii_case("json") || lang.eq_ignore_ascii_case("jsonc") {
            Some(Box::new(JsonHighlighter::new(dark)))
        } else {
            None
        }
    })
}

fn tokenize_json(text: &str) -> Vec<(Range<usize>, TokKind)> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut out = Vec::new();

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }

        // 字符串（若后面跳过空白紧跟 ':' 则识别为 Key）
        if b == b'"' {
            let start = i;
            i += 1;
            let mut esc = false;
            while i < len {
                let c = bytes[i];
                if esc {
                    esc = false;
                    i += 1;
                } else if c == b'\\' {
                    esc = true;
                    i += 1;
                } else if c == b'"' {
                    i += 1;
                    break;
                } else if c == b'\n' {
                    // 未闭合字符串及时截止，避免整篇后续变色
                    break;
                } else {
                    i += 1;
                }
            }
            let mut j = i;
            while j < len && matches!(bytes[j], b' ' | b'\t') {
                j += 1;
            }
            let kind = if j < len && bytes[j] == b':' {
                TokKind::Key
            } else {
                TokKind::String
            };
            out.push((start..i, kind));
            continue;
        }

        // 注释（支持 JSONC 的 // 和 /* */）
        if b == b'/' && i + 1 < len {
            if bytes[i + 1] == b'/' {
                let start = i;
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
                out.push((start..i, TokKind::Comment));
                continue;
            }
            if bytes[i + 1] == b'*' {
                let start = i;
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
                out.push((start..i, TokKind::Comment));
                continue;
            }
        }

        // 数字
        if b.is_ascii_digit() || (b == b'-' && i + 1 < len && bytes[i + 1].is_ascii_digit()) {
            let start = i;
            i += 1;
            while i < len
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'.' | b'e' | b'E' | b'+' | b'-'))
            {
                i += 1;
            }
            out.push((start..i, TokKind::Number));
            continue;
        }

        // 关键字：true / false / null
        if b.is_ascii_alphabetic() {
            let start = i;
            while i < len && bytes[i].is_ascii_alphanumeric() {
                i += 1;
            }
            let word = &bytes[start..i];
            if word == b"true" || word == b"false" || word == b"null" {
                out.push((start..i, TokKind::Keyword));
            }
            continue;
        }

        // 标点
        if matches!(b, b'{' | b'}' | b'[' | b']' | b':' | b',') {
            out.push((i..i + 1, TokKind::Punctuation));
            i += 1;
            continue;
        }

        // 非 ASCII UTF-8 字符整体跳过，保持 byte boundary 安全
        if let Some(ch) = text[i..].chars().next() {
            i += ch.len_utf8();
        } else {
            i += 1;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_json_keys_strings_numbers_keywords() {
        let src = r#"{"name":"xon","count":42,"ok":true,"empty":null}"#;
        let toks = tokenize_json(src);
        assert!(toks.iter().any(|(r, k)| &src[r.clone()] == "\"name\"" && *k == TokKind::Key));
        assert!(toks.iter().any(|(r, k)| &src[r.clone()] == "\"xon\"" && *k == TokKind::String));
        assert!(toks.iter().any(|(r, k)| &src[r.clone()] == "42" && *k == TokKind::Number));
        assert!(toks.iter().any(|(r, k)| &src[r.clone()] == "true" && *k == TokKind::Keyword));
        assert!(toks.iter().any(|(r, k)| &src[r.clone()] == "null" && *k == TokKind::Keyword));
    }

    #[test]
    fn styles_cover_range_without_gaps_or_overlaps() {
        let src = r#"{"a": "中文", "b": 1}"#;
        let mut h = JsonHighlighter::new(true);
        h.retokenize(src);
        let spans = h.styles(&(0..src.len()), &DummyResolver);
        let mut pos = 0;
        for (r, _) in spans {
            assert_eq!(r.start, pos);
            assert!(r.end > r.start);
            pos = r.end;
        }
        assert_eq!(pos, src.len());
    }

    #[test]
    fn computes_multiline_json_fold_ranges() {
        let src = "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": 3\n}";
        let folds = compute_json_fold_ranges(src);
        assert!(folds.iter().any(|r| r.start_line == 0 && r.end_line == 6));
        assert!(folds.iter().any(|r| r.start_line == 1 && r.end_line == 4));
    }

    struct DummyResolver;
    impl HighlightStyleResolver for DummyResolver {
        fn style(&self, _: &str) -> Option<HighlightStyle> {
            None
        }
    }
}
