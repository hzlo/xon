use std::f64::consts::{E, PI};

/// 数据库 / Excel 多行数值列的统计结果
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnStats {
    pub count: usize,
    pub sum: f64,
    pub avg: f64,
    pub min: f64,
    pub max: f64,
    pub sum_formatted: String,
    pub avg_formatted: String,
    pub min_formatted: String,
    pub max_formatted: String,
    pub skipped: usize,
}

/// 识别并统计从数据库查询结果或 Excel 复制过来的一列数字。
/// 支持换行/制表符/多空格分隔、千分位逗号、常见货币符号、首行表头与空值 `NULL`。
pub fn parse_column_stats(raw: &str) -> Option<ColumnStats> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    // 排除明显是普通数学表达式的情况
    if trimmed.lines().count() == 1
        && (trimmed.contains('+') || trimmed.contains('*') || trimmed.contains('/') || trimmed.contains('^'))
    {
        return None;
    }

    let tokens: Vec<&str> = if trimmed.contains('\n') || trimmed.contains('\r') || trimmed.contains('\t') {
        trimmed
            .split(['\n', '\r', '\t'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        trimmed
            .split_whitespace()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect()
    };

    if tokens.len() < 2 {
        return None;
    }

    let mut values: Vec<f64> = Vec::new();
    let mut skipped = 0usize;
    let mut non_numeric_body = 0usize;

    for (idx, tok) in tokens.iter().enumerate() {
        if let Some(v) = parse_loose_number(tok) {
            values.push(v);
        } else {
            let lower = tok.to_ascii_lowercase();
            let is_null_like = matches!(lower.as_str(), "null" | "none" | "n/a" | "na" | "-" | "--");
            if is_null_like {
                skipped += 1;
            } else if idx == 0 {
                // 允许首行是数据库/Excel 表头（如 "amount" / "金额"）
                skipped += 1;
            } else {
                non_numeric_body += 1;
            }
        }
    }

    // 至少 2 个有效数字；主体非数字项不能太多，避免把普通英文句子误判
    if values.len() < 2 || non_numeric_body > 0 {
        return None;
    }

    let count = values.len();
    let sum: f64 = values.iter().sum();
    let avg = sum / (count as f64);
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);

    Some(ColumnStats {
        count,
        sum,
        avg,
        min,
        max,
        sum_formatted: format_number(sum),
        avg_formatted: format_number(avg),
        min_formatted: format_number(min),
        max_formatted: format_number(max),
        skipped,
    })
}

fn parse_loose_number(raw: &str) -> Option<f64> {
    let mut s = raw.trim().trim_matches(|c| c == '"' || c == '\'');
    for sym in ["¥", "￥", "$", "€", "£", "RMB", "CNY", "USD"] {
        if let Some(rest) = s.strip_prefix(sym) {
            s = rest.trim();
        }
    }
    if s.is_empty() {
        return None;
    }
    let clean: String = s.chars().filter(|&c| c != ',' && c != '_').collect();
    // 不允许出现算术运算符（除了开头负号/正号或科学计数法指数符号）
    let v = clean.parse::<f64>().ok()?;
    if v.is_finite() { Some(v) } else { None }
}

/// 表达式求值结果
#[derive(Debug, Clone, PartialEq)]
pub struct CalcResult {
    pub value: f64,
    pub formatted: String,
}

/// 判断用户输入是否像一个数学计算表达式（用于 Launcher 实时直出计算）。
/// 避免把普通搜索词（如 `vscode`、`2`、`app-v2`、`http://`）误判成算式。
pub fn is_calc_expression(raw: &str) -> bool {
    let s = raw.trim();
    if s.len() < 2 {
        return false;
    }
    if s.contains("://") || s.contains('\\') || s.contains("::") {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    let has_digit = s.chars().any(|c| c.is_ascii_digit());
    let has_op = s.chars().any(|c| matches!(c, '+' | '-' | '*' | '/' | '^' | '%'));
    let has_func = ["sqrt(", "abs(", "round(", "floor(", "ceil(", "sin(", "cos(", "tan(", "ln(", "log(", "log10(", "pow(", "min(", "max("]
        .iter()
        .any(|f| lower.contains(f));
    let has_const = lower == "pi" || lower == "e";

    if !(has_digit && (has_op || has_func)) && !has_func && !has_const {
        return false;
    }
    // 仅允许合法数学字符（数字、运算符、括号、逗号、小数点、空白、字母用于函数/常量）
    if !s.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(c, '+' | '-' | '*' | '/' | '^' | '%' | '(' | ')' | '.' | ',' | ' ' | '\t' | '×' | '÷' | '−')
    }) {
        return false;
    }
    eval_expression(s, None).is_ok()
}

/// 计算数学表达式，`last_ans` 用于支持 `ans` 引用上一行结果。
pub fn eval_expression(raw: &str, last_ans: Option<f64>) -> Result<CalcResult, String> {
    let normalized = normalize_expr(raw);
    if normalized.is_empty() {
        return Err("空表达式".into());
    }
    let tokens = tokenize(&normalized)?;
    if tokens.is_empty() {
        return Err("空表达式".into());
    }
    let mut parser = Parser {
        tokens: &tokens,
        pos: 0,
        last_ans,
    };
    let val = parser.parse_expr()?;
    if parser.pos < parser.tokens.len() {
        return Err(format!("无法解析多余符号: {:?}", parser.tokens[parser.pos]));
    }
    if !val.is_finite() {
        return Err(if val.is_nan() {
            "结果无效 (NaN)".into()
        } else {
            "结果溢出 (Infinity)".into()
        });
    }
    Ok(CalcResult {
        value: val,
        formatted: format_number(val),
    })
}

/// 将浮点数格式化为整洁可读的字符串（抑制 0.30000000000000004 等浮点毛刺）。
pub fn format_number(v: f64) -> String {
    if v == 0.0 || v.abs() < 1e-14 {
        return "0".into();
    }
    let abs = v.abs();
    if abs >= 1e15 || abs < 1e-9 {
        let s = format!("{v:.10e}");
        return s;
    }
    // 尝试 12 位有效小数并裁掉尾零
    let s = format!("{v:.12}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    // 若刚好非常接近某个整数（如 2.999999999999）
    let rounded = v.round();
    if (v - rounded).abs() < 1e-11 && rounded.abs() < 1e15 {
        return format!("{rounded:.0}");
    }
    if trimmed == "-0" || trimmed.is_empty() {
        "0".into()
    } else {
        trimmed.to_owned()
    }
}

fn normalize_expr(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        match ch {
            '×' => out.push('*'),
            '÷' => out.push('/'),
            '−' | '—' => out.push('-'),
            '（' => out.push('('),
            '）' => out.push(')'),
            '，' => out.push(','),
            '＝' | '=' => {}
            _ => out.push(ch),
        }
    }
    // 替换中文全角后的符号
    out.replace('×', "*")
        .replace('÷', "/")
        .replace('−', "-")
        .replace('—', "-")
        .replace('＝', "")
        .trim()
        .to_owned()
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Percent,
    LParen,
    RParen,
    Comma,
}

fn tokenize(s: &str) -> Result<Vec<Token>, String> {
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut tokens = Vec::new();
    while i < bytes.len() {
        let ch = bytes[i] as char;
        if ch.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if ch.is_ascii_digit() || ch == '.' {
            let start = i;
            let mut seen_dot = ch == '.';
            i += 1;
            while i < bytes.len() {
                let c = bytes[i] as char;
                if c.is_ascii_digit() {
                    i += 1;
                } else if c == '.' && !seen_dot {
                    seen_dot = true;
                    i += 1;
                } else if (c == 'e' || c == 'E') && i > start {
                    // 科学计数法 e.g. 1e5, 2.5e-3
                    if let Some(&next) = bytes.get(i + 1) {
                        if (next as char).is_ascii_digit() || next == b'+' || next == b'-' {
                            i += 1;
                            if bytes[i] == b'+' || bytes[i] == b'-' {
                                i += 1;
                            }
                            while i < bytes.len() && (bytes[i] as char).is_ascii_digit() {
                                i += 1;
                            }
                            break;
                        }
                    }
                    break;
                } else if c == '_' {
                    i += 1;
                } else {
                    break;
                }
            }
            let num_str: String = s[start..i].chars().filter(|&c| c != '_').collect();
            let v = num_str
                .parse::<f64>()
                .map_err(|_| format!("无效数字: {num_str}"))?;
            tokens.push(Token::Number(v));
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                let c = bytes[i] as char;
                if c.is_ascii_alphanumeric() || c == '_' {
                    i += 1;
                } else {
                    break;
                }
            }
            tokens.push(Token::Ident(s[start..i].to_ascii_lowercase()));
            continue;
        }
        let tok = match ch {
            '+' => Token::Plus,
            '-' => Token::Minus,
            '*' => Token::Star,
            '/' => Token::Slash,
            '^' => Token::Caret,
            '%' => Token::Percent,
            '(' => Token::LParen,
            ')' => Token::RParen,
            ',' => Token::Comma,
            _ => return Err(format!("不支持的字符: {ch}")),
        };
        tokens.push(tok);
        i += 1;
    }
    Ok(tokens)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    last_ans: Option<f64>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let tok = self.tokens.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn parse_expr(&mut self) -> Result<f64, String> {
        let mut left = self.parse_term()?;
        loop {
            match self.peek() {
                Some(Token::Plus) => {
                    self.next();
                    let right = self.parse_term()?;
                    left += right;
                }
                Some(Token::Minus) => {
                    self.next();
                    let right = self.parse_term()?;
                    left -= right;
                }
                _ => break,
            }
        }
        Ok(left)
    }

    fn parse_term(&mut self) -> Result<f64, String> {
        let mut left = self.parse_unary()?;
        loop {
            match self.peek() {
                Some(Token::Star) => {
                    self.next();
                    let right = self.parse_unary()?;
                    left *= right;
                }
                Some(Token::Slash) => {
                    self.next();
                    let right = self.parse_unary()?;
                    if right == 0.0 {
                        return Err("除数不能为 0".into());
                    }
                    left /= right;
                }
                // 支持隐式乘法：如 2(3+4) 或 2pi
                Some(Token::LParen) | Some(Token::Ident(_)) => {
                    let right = self.parse_unary()?;
                    left *= right;
                }
                _ => break,
            }
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<f64, String> {
        match self.peek() {
            Some(Token::Plus) => {
                self.next();
                self.parse_unary()
            }
            Some(Token::Minus) => {
                self.next();
                Ok(-self.parse_unary()?)
            }
            _ => self.parse_power(),
        }
    }

    fn parse_power(&mut self) -> Result<f64, String> {
        let base = self.parse_postfix()?;
        if matches!(self.peek(), Some(Token::Caret)) {
            self.next();
            let exp = self.parse_unary()?;
            Ok(base.powf(exp))
        } else {
            Ok(base)
        }
    }

    fn parse_postfix(&mut self) -> Result<f64, String> {
        let mut val = self.parse_primary()?;
        while matches!(self.peek(), Some(Token::Percent)) {
            self.next();
            val /= 100.0;
        }
        Ok(val)
    }

    fn parse_primary(&mut self) -> Result<f64, String> {
        match self.next() {
            Some(Token::Number(n)) => Ok(n),
            Some(Token::LParen) => {
                let val = self.parse_expr()?;
                match self.next() {
                    Some(Token::RParen) => Ok(val),
                    _ => Err("缺少右括号 )".into()),
                }
            }
            Some(Token::Ident(name)) => {
                if matches!(self.peek(), Some(Token::LParen)) {
                    self.next();
                    let mut args = Vec::new();
                    if !matches!(self.peek(), Some(Token::RParen)) {
                        loop {
                            args.push(self.parse_expr()?);
                            if matches!(self.peek(), Some(Token::Comma)) {
                                self.next();
                            } else {
                                break;
                            }
                        }
                    }
                    match self.next() {
                        Some(Token::RParen) => {}
                        _ => return Err(format!("函数 {name} 缺少右括号 )")),
                    }
                    eval_func(&name, &args)
                } else {
                    match name.as_str() {
                        "pi" => Ok(PI),
                        "e" => Ok(E),
                        "ans" => self
                            .last_ans
                            .ok_or_else(|| "暂无上一条结果 ans".to_string()),
                        _ => Err(format!("未知变量或函数: {name}")),
                    }
                }
            }
            other => Err(format!("语法错误，遇到意外符号: {other:?}")),
        }
    }
}

fn eval_func(name: &str, args: &[f64]) -> Result<f64, String> {
    let need_one = || -> Result<f64, String> {
        if args.len() != 1 {
            return Err(format!("函数 {name} 需要 1 个参数"));
        }
        Ok(args[0])
    };
    match name {
        "sqrt" => {
            let x = need_one()?;
            if x < 0.0 {
                return Err("负数不能开平方".into());
            }
            Ok(x.sqrt())
        }
        "abs" => Ok(need_one()?.abs()),
        "round" => {
            if args.len() == 1 {
                Ok(args[0].round())
            } else if args.len() == 2 {
                let p = 10f64.powi(args[1].clamp(0.0, 12.0) as i32);
                Ok((args[0] * p).round() / p)
            } else {
                Err("round 需要 1 或 2 个参数".into())
            }
        }
        "floor" => Ok(need_one()?.floor()),
        "ceil" => Ok(need_one()?.ceil()),
        "sin" => Ok(need_one()?.sin()),
        "cos" => Ok(need_one()?.cos()),
        "tan" => Ok(need_one()?.tan()),
        "ln" => {
            let x = need_one()?;
            if x <= 0.0 {
                return Err("ln 参数必须大于 0".into());
            }
            Ok(x.ln())
        }
        "log" | "log10" => {
            let x = need_one()?;
            if x <= 0.0 {
                return Err("log 参数必须大于 0".into());
            }
            Ok(x.log10())
        }
        "pow" => {
            if args.len() != 2 {
                return Err("pow 需要 2 个参数".into());
            }
            Ok(args[0].powf(args[1]))
        }
        "min" => args
            .iter()
            .copied()
            .reduce(f64::min)
            .ok_or_else(|| "min 至少需要 1 个参数".into()),
        "max" => args
            .iter()
            .copied()
            .reduce(f64::max)
            .ok_or_else(|| "max 至少需要 1 个参数".into()),
        _ => Err(format!("不支持的函数: {name}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_basic_and_advanced_expressions() {
        assert_eq!(eval_expression("1+2", None).unwrap().formatted, "3");
        assert_eq!(eval_expression("2*3", None).unwrap().formatted, "6");
        assert_eq!(eval_expression("(10 + 20) * 0.5", None).unwrap().formatted, "15");
        assert_eq!(eval_expression("0.1 + 0.2", None).unwrap().formatted, "0.3");
        assert_eq!(eval_expression("2^10", None).unwrap().formatted, "1024");
        assert_eq!(eval_expression("2(3+4)", None).unwrap().formatted, "14");
        assert_eq!(eval_expression("200 * 15%", None).unwrap().formatted, "30");
        assert_eq!(eval_expression("sqrt(16) + max(1, 5, 3)", None).unwrap().formatted, "9");
        assert_eq!(eval_expression("ans * 2", Some(6.0)).unwrap().formatted, "12");
        assert_eq!(eval_expression("3 × 4 ÷ 2", None).unwrap().formatted, "6");
    }

    #[test]
    fn parses_database_and_excel_columns() {
        let col = "金额\n1,200.50\n300\nNULL\n¥499.5\n";
        let stats = parse_column_stats(col).unwrap();
        assert_eq!(stats.count, 3);
        assert_eq!(stats.sum_formatted, "2000");
        assert_eq!(stats.min_formatted, "300");
        assert_eq!(stats.max_formatted, "1200.5");

        let single_line = "100 200 300.5";
        let s2 = parse_column_stats(single_line).unwrap();
        assert_eq!(s2.sum_formatted, "600.5");

        assert!(parse_column_stats("1+2").is_none());
        assert!(parse_column_stats("hello world").is_none());
    }

    #[test]
    fn filters_non_calc_queries() {
        assert!(is_calc_expression("1+2"));
        assert!(is_calc_expression("sqrt(9)"));
        assert!(is_calc_expression("100*0.8"));
        assert!(!is_calc_expression("vscode"));
        assert!(!is_calc_expression("12345"));
        assert!(!is_calc_expression("http://localhost:8080"));
        assert!(!is_calc_expression("a-b"));
    }
}
