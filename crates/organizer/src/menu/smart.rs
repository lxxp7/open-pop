//! Smart input: inline calculator and web search.
//!
//! Everything is pure. The arithmetic evaluator is hand-written (recursive
//! descent, bounded depth and length): it calls neither `eval` nor a shell, and
//! only reads digits, `+ - * / ^`, parentheses and spaces. The web search only
//! builds an `argv` for `xdg-open` whose query is percent-encoded: no input
//! character reaches the command line as is.

const MAX_EXPR: usize = 120;
const MAX_DEPTH: usize = 24;
const MAX_QUERY: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tok {
    Num(f64),
    Op(char),
    Open,
    Close,
}

fn tokenize(s: &str) -> Option<Vec<Tok>> {
    let mut out = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            ' ' | '\u{a0}' => i += 1,
            '0'..='9' | '.' | ',' => {
                let start = i;
                while i < chars.len() && matches!(chars[i], '0'..='9' | '.' | ',') {
                    i += 1;
                }
                // A decimal comma counts as a point.
                let text: String = chars[start..i]
                    .iter()
                    .map(|&c| if c == ',' { '.' } else { c })
                    .collect();
                if text.matches('.').count() > 1 {
                    return None;
                }
                // An oversized literal (400 digits) gives infinity: rejected.
                let n: f64 = text.parse().ok()?;
                if !n.is_finite() {
                    return None;
                }
                out.push(Tok::Num(n));
            }
            '+' | '-' | '*' | '/' | '^' => {
                out.push(Tok::Op(c));
                i += 1;
            }
            '×' | '·' => {
                out.push(Tok::Op('*'));
                i += 1;
            }
            '÷' | ':' => {
                out.push(Tok::Op('/'));
                i += 1;
            }
            '(' => {
                out.push(Tok::Open);
                i += 1;
            }
            ')' => {
                out.push(Tok::Close);
                i += 1;
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Result of an operation `r` if it is a finite number, and neither an
/// overflow (infinity) nor a vanishing (`underflow`: a product of non-zero
/// numbers that falls to 0 would display "0", which is wrong).
fn checked(r: f64, nonzero_operands: bool) -> Option<f64> {
    (r.is_finite() && !(r == 0.0 && nonzero_operands)).then_some(r)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<Tok> {
        self.toks.get(self.pos).copied()
    }

    /// expr := term (('+' | '-') term)*
    fn expr(&mut self, depth: usize) -> Option<f64> {
        if depth > MAX_DEPTH {
            return None;
        }
        let mut v = self.term(depth)?;
        while let Some(Tok::Op(op @ ('+' | '-'))) = self.peek() {
            self.pos += 1;
            let r = self.term(depth)?;
            // `a - b` can be 0 without issue: no underflow check.
            v = checked(if op == '+' { v + r } else { v - r }, false)?;
        }
        Some(v)
    }

    /// term := unary (('*' | '/') unary)*
    fn term(&mut self, depth: usize) -> Option<f64> {
        let mut v = self.unary(depth)?;
        while let Some(Tok::Op(op @ ('*' | '/'))) = self.peek() {
            self.pos += 1;
            let r = self.unary(depth)?;
            if op == '/' && r == 0.0 {
                return None;
            }
            let nonzero = v != 0.0 && r != 0.0;
            v = checked(if op == '*' { v * r } else { v / r }, nonzero)?;
        }
        Some(v)
    }

    /// unary := ('+' | '-') unary | power   (`-2^2` is -4)
    fn unary(&mut self, depth: usize) -> Option<f64> {
        if depth > MAX_DEPTH {
            return None;
        }
        match self.peek()? {
            Tok::Op('-') => {
                self.pos += 1;
                Some(-self.unary(depth + 1)?)
            }
            Tok::Op('+') => {
                self.pos += 1;
                self.unary(depth + 1)
            }
            _ => self.power(depth),
        }
    }

    /// power := atom ('^' unary)?   (right-associative: `2^3^2` = 2^9)
    fn power(&mut self, depth: usize) -> Option<f64> {
        let base = self.atom(depth)?;
        if let Some(Tok::Op('^')) = self.peek() {
            self.pos += 1;
            let exp = self.unary(depth + 1)?;
            return checked(base.powf(exp), base != 0.0);
        }
        Some(base)
    }

    fn atom(&mut self, depth: usize) -> Option<f64> {
        match self.peek()? {
            Tok::Num(n) => {
                self.pos += 1;
                Some(n)
            }
            Tok::Open => {
                self.pos += 1;
                let v = self.expr(depth + 1)?;
                match self.peek()? {
                    Tok::Close => {
                        self.pos += 1;
                        Some(v)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

/// Evaluates an arithmetic expression; `None` if it is not one, if it is too
/// long, divides by zero or does not give a finite number. A plain value ("42")
/// or a parenthesized number is **not** a calculation (no operator): the menu
/// has nothing to offer.
pub fn eval(input: &str) -> Option<f64> {
    let s = input.trim();
    if s.is_empty() || s.chars().count() > MAX_EXPR {
        return None;
    }
    let toks = tokenize(s)?;
    let has_binary = toks.iter().enumerate().any(|(i, t)| {
        matches!(t, Tok::Op(_)) && i > 0 && matches!(toks[i - 1], Tok::Num(_) | Tok::Close)
    });
    if !has_binary {
        return None;
    }
    let mut p = Parser { toks, pos: 0 };
    let v = p.expr(0)?;
    (p.pos == p.toks.len() && v.is_finite()).then_some(v)
}

const SCI_HIGH: f64 = 1e15;
const SCI_LOW: f64 = 1e-6;

/// Writes a result: integer without decimals, otherwise at most 10
/// significant digits, trailing zeros removed; scientific notation (`1e300`) for
/// extreme magnitudes, never "-0".
pub fn format_number(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    if v.abs() >= SCI_HIGH || v.abs() < SCI_LOW {
        let s = format!("{v:.9e}");
        return match s.split_once('e') {
            Some((mantissa, exp)) => {
                let m = mantissa.trim_end_matches('0').trim_end_matches('.');
                format!("{m}e{exp}")
            }
            None => s,
        };
    }
    if v == v.trunc() {
        return format!("{}", v as i64);
    }
    let mag = v.abs().log10().floor() as i32;
    let digits = (9 - mag).clamp(0, 15) as usize;
    let s = format!("{v:.digits$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    };
    if s == "-0" {
        "0".to_string()
    } else {
        s
    }
}

pub fn web_query(input: &str) -> Option<String> {
    let s = input.trim_start();
    let rest = s
        .strip_prefix('?')
        .or_else(|| s.strip_prefix("g "))
        .or_else(|| s.strip_prefix("web "))?;
    let q: String = rest
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_QUERY)
        .collect();
    (!q.is_empty()).then_some(q)
}

/// Percent encoding (RFC 3986): only unreserved characters pass through.
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn web_url(query: &str) -> String {
    format!("https://duckduckgo.com/?q={}", percent_encode(query))
}

pub fn web_cmd(query: &str) -> Vec<String> {
    vec!["xdg-open".to_string(), web_url(query)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calc(s: &str) -> Option<String> {
        eval(s).map(format_number)
    }

    #[test]
    fn evaluates_basic_arithmetic_with_precedence() {
        assert_eq!(calc("2+3*4").as_deref(), Some("14"));
        assert_eq!(calc("(2+3)*4").as_deref(), Some("20"));
        assert_eq!(calc("10/4").as_deref(), Some("2.5"));
        assert_eq!(
            calc("2^3^2").as_deref(),
            Some("512"),
            "right-associative power"
        );
        assert_eq!(calc("-2^2").as_deref(), Some("-4"), "^ before the sign");
        assert_eq!(calc("2^-1").as_deref(), Some("0.5"));
        assert_eq!(calc("2*-3").as_deref(), Some("-6"));
        assert_eq!(calc(" 7 - 2 - 1 ").as_deref(), Some("4"));
        assert_eq!(calc("1,5*2").as_deref(), Some("3"), "decimal comma");
        assert_eq!(calc("6×7").as_deref(), Some("42"));
        assert_eq!(calc("8÷2").as_deref(), Some("4"));
    }

    #[test]
    fn rejects_everything_that_is_not_plain_arithmetic() {
        for bad in [
            "",
            "42",
            "-5",
            "(7)",
            "2+",
            "+*3",
            "(2+3",
            "2+3)",
            "1..2+1",
            "1.2.3+1",
            "abc",
            "2+a",
            "$(id)",
            "1; rm -rf /",
            "`ls`",
            "2 3",
            "5/0",
            "0/0",
            "99999^99999",
            "2**3",
        ] {
            assert_eq!(eval(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn bounds_length_and_nesting() {
        let long = "1+".repeat(80) + "1";
        assert_eq!(eval(&long), None, "too long");
        let deep = format!("{}1+1{}", "(".repeat(40), ")".repeat(40));
        assert_eq!(eval(&deep), None, "too deep");
        let ok = format!("{}1+1{}", "(".repeat(10), ")".repeat(10));
        assert_eq!(calc(&ok).as_deref(), Some("2"));
        let signs = format!("{}1+1", "-".repeat(200));
        assert_eq!(eval(&signs), None);
    }

    #[test]
    fn formats_numbers_compactly() {
        assert_eq!(format_number(14.0), "14");
        assert_eq!(format_number(-0.5), "-0.5");
        assert_eq!(format_number(1.0 / 3.0), "0.3333333333");
        assert_eq!(format_number(1234567.891), "1234567.891");
        assert_eq!(format_number(0.1 + 0.2), "0.3");
        assert_eq!(format_number(1e20), "1e20");
        assert_eq!(format_number(1e300), "1e300");
        assert_eq!(format_number(1.5e15), "1.5e15");
        assert_eq!(format_number(-2.5e-300), "-2.5e-300");
        assert_eq!(format_number(1e-7), "1e-7");
        assert_eq!(format_number(999_999_999_999_999.0), "999999999999999");
        assert_eq!(format_number(0.000_001), "0.000001");
        assert_eq!(format_number(-0.0), "0");
        assert_eq!(format_number(0.0), "0");
        assert!(format_number(-1e-300) != "-0");
        assert_eq!(format_number(1.0 / 3.0), "0.3333333333");
    }

    #[test]
    fn non_finite_or_vanishing_intermediates_are_rejected() {
        for bad in [
            "1/10^400", // infinitete intermediate then division
            "10^400",   // infinite
            "10^400-10^400",
            "10^400*0",
            "(10^300*10^300)/10^300",
            "10^-400", // vanishes
            "1e5+1",   // no exponent in the input
        ] {
            assert_eq!(eval(bad), None, "{bad:?}");
        }
        let huge = format!("{}1+1", "9".repeat(400));
        assert_eq!(eval(&huge), None, "oversized literal");
        assert_eq!(calc("10^300*1").as_deref(), Some("1e300"));
        assert_eq!(calc("-1/10^300").as_deref(), Some("-1e-300"));
        assert_eq!(calc("5-5").as_deref(), Some("0"));
        assert_eq!(calc("0*10^300").as_deref(), Some("0"));
    }

    #[test]
    fn web_prefixes_and_encoding() {
        assert_eq!(web_query("? rust gtk4").as_deref(), Some("rust gtk4"));
        assert_eq!(web_query("gmeteo"), None, "g without a space after");
        assert_eq!(
            web_query("g m\u{e9}t\u{e9}o paris").as_deref(),
            Some("m\u{e9}t\u{e9}o paris")
        );
        assert_eq!(web_query("web pop os").as_deref(), Some("pop os"));
        assert_eq!(web_query("?"), None);
        assert_eq!(web_query("?   "), None);
        assert_eq!(web_query("firefox"), None);
        assert_eq!(percent_encode("a b&c=d/\u{e9}"), "a%20b%26c%3Dd%2F%C3%A9");
        assert_eq!(web_url("a b"), "https://duckduckgo.com/?q=a%20b");
        let hostile = "x\" ; rm -rf ~ #";
        let argv = web_cmd(hostile);
        assert_eq!(argv[0], "xdg-open");
        assert_eq!(argv.len(), 2, "a single argument, never split");
        let url = &argv[1];
        assert!(url.starts_with("https://duckduckgo.com/?q="));
        assert!(
            url.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.~%:/?=".contains(c)),
            "{url}"
        );
    }

    #[test]
    fn web_query_is_capped_and_stripped_of_control_characters() {
        let q = web_query(&format!("?{}", "a".repeat(500))).unwrap();
        assert_eq!(q.chars().count(), MAX_QUERY);
        assert_eq!(web_query("?a\nb\u{0}c").as_deref(), Some("abc"));
    }
}
