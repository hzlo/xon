use encoding_rs::{CoderResult, Decoder, GBK, UTF_8};

pub const MAX_LOG_LINE_BYTES: usize = 1024 * 1024;
pub const ENCODE_PROBE_WINDOW: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EncodeVerdict {
    Undecided,
    Utf8,
    Gbk,
}

fn probe_encoding(buf: &[u8]) -> EncodeVerdict {
    match std::str::from_utf8(buf) {
        Ok(s) => {
            if s.bytes().any(|b| b >= 0x80) || buf.len() >= ENCODE_PROBE_WINDOW {
                EncodeVerdict::Utf8
            } else {
                EncodeVerdict::Undecided
            }
        }
        Err(e) => {
            if e.error_len().is_some() {
                EncodeVerdict::Gbk
            } else if buf.len() >= ENCODE_PROBE_WINDOW {
                EncodeVerdict::Utf8
            } else {
                EncodeVerdict::Undecided
            }
        }
    }
}

enum DecodeMode {
    Probe(Vec<u8>),
    Utf8(Decoder),
    Gbk(Decoder),
}

pub struct LineDecoder {
    mode: DecodeMode,
    carry: String,
    search_from: usize,
    scratch: String,
    cr_open: bool,
}

impl Default for LineDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl LineDecoder {
    pub fn new() -> Self {
        Self {
            mode: DecodeMode::Probe(Vec::new()),
            carry: String::new(),
            search_from: 0,
            scratch: String::new(),
            cr_open: false,
        }
    }

    pub fn feed_events(&mut self, chunk: &[u8], eof: bool, out: &mut Vec<(String, bool)>) {
        if !matches!(self.mode, DecodeMode::Probe(_)) {
            self.decode_chunk(chunk, eof, out);
            return;
        }
        let mut pending =
            match std::mem::replace(&mut self.mode, DecodeMode::Utf8(UTF_8.new_decoder())) {
                DecodeMode::Probe(p) => p,
                _ => unreachable!(),
            };
        if !pending.is_empty() {
            pending.extend_from_slice(chunk);
        } else {
            let ascii_end = chunk.iter().position(|&b| b >= 0x80).unwrap_or(chunk.len());
            let (prefix, rest) = chunk.split_at(ascii_end);
            if !prefix.is_empty() {
                self.decode_chunk(prefix, false, out);
            }
            if !rest.is_empty() {
                pending.extend_from_slice(rest);
            }
        }
        let verdict = probe_encoding(&pending);
        if verdict == EncodeVerdict::Undecided && !eof {
            self.mode = DecodeMode::Probe(pending);
            return;
        }
        let bytes = std::mem::take(&mut pending);
        self.mode = if verdict == EncodeVerdict::Gbk {
            DecodeMode::Gbk(GBK.new_decoder())
        } else {
            DecodeMode::Utf8(UTF_8.new_decoder())
        };
        self.decode_chunk(&bytes, eof, out);
    }

    fn decode_chunk(&mut self, chunk: &[u8], last: bool, out: &mut Vec<(String, bool)>) {
        let dec = match &mut self.mode {
            DecodeMode::Probe(_) => return,
            DecodeMode::Utf8(d) => d,
            DecodeMode::Gbk(d) => d,
        };
        self.scratch.clear();
        self.scratch.reserve(chunk.len() * 3 + 16);
        let mut src = chunk;
        loop {
            let (result, read, _) = dec.decode_to_string(src, &mut self.scratch, last);
            src = &src[read..];
            match result {
                CoderResult::InputEmpty => break,
                CoderResult::OutputFull => self.scratch.reserve(src.len() * 3 + 4096),
            }
            if src.is_empty() {
                break;
            }
        }
        self.carry.push_str(&self.scratch);
        self.split_lines(out);
        if !last {
            self.flush_cr_updates(out);
        }
        if self.carry.len() > MAX_LOG_LINE_BYTES {
            let mut cut = MAX_LOG_LINE_BYTES;
            while cut > 0 && !self.carry.is_char_boundary(cut) {
                cut -= 1;
            }
            if cut > 0 {
                let tail = self.carry.split_off(cut);
                let head = std::mem::replace(&mut self.carry, tail);
                out.push((head, std::mem::take(&mut self.cr_open)));
                self.search_from = 0;
            }
        }
    }

    fn split_lines(&mut self, out: &mut Vec<(String, bool)>) {
        loop {
            let search_from = self.search_from.min(self.carry.len());
            let Some(rel) = self.carry[search_from..].find('\n') else {
                self.search_from = self.carry.len();
                break;
            };
            let pos = search_from + rel;
            let rest = self.carry.split_off(pos + 1);
            let mut line = std::mem::replace(&mut self.carry, rest);
            trim_eol(&mut line);
            if line.contains('\r') {
                line = collapse_cr(&line);
            }
            if self.cr_open && line.is_empty() {
                self.cr_open = false;
            } else {
                out.push((line, std::mem::take(&mut self.cr_open)));
            }
            self.search_from = 0;
        }
    }

    fn flush_cr_updates(&mut self, out: &mut Vec<(String, bool)>) {
        let Some(last_cr) = self.carry.rfind('\r') else {
            return;
        };
        let tail = self.carry.split_off(last_cr + 1);
        let head = std::mem::replace(&mut self.carry, tail);
        let text = collapse_cr(&head);
        if !text.is_empty() {
            out.push((text, self.cr_open));
            self.cr_open = true;
        }
        self.search_from = 0;
    }

    pub fn flush_tail_events(&mut self, out: &mut Vec<(String, bool)>) {
        if !self.carry.is_empty() {
            let mut line = std::mem::take(&mut self.carry);
            trim_eol(&mut line);
            if line.contains('\r') {
                line = collapse_cr(&line);
            }
            if !line.is_empty() {
                out.push((line, std::mem::take(&mut self.cr_open)));
            }
        }
        self.cr_open = false;
        self.search_from = 0;
    }
}

fn collapse_cr(raw: &str) -> String {
    raw.rsplit('\r')
        .find(|seg| !seg.is_empty())
        .unwrap_or("")
        .to_owned()
}

fn trim_eol(s: &mut String) {
    while s.ends_with('\n') || s.ends_with('\r') {
        s.pop();
    }
}
