//! The small integer arithmetic a rule can do on the text of its groups: a guard (`{"number_holds": "k0 - j0 == s / 2"}`,
//! or `"holds"` beside `"asm_matches"`) and a computed literal in a template (`{=s / 2}`, `{=n:x}` in hexadecimal).
//!
//! A name is a group's text read as an integer literal (`16`, `-16`, `0x40`); `hex(name)` reads it as bare hexadecimal
//! digits, as an address in a symbol's name is written, and `address(name)` is where the symbol it names lies (the
//! lookup is asked for `address:name`; the rule engine reads it from the target's listing). `+ - * / %`, `<<` (by 0 to 62, looser than
//! `+`), `width(mask)` (the bits of a mask of low ones), parentheses, one comparison per clause and `&&` between clauses. A division that does not come out even has no value, so it never holds and writes nothing.

/// What `name` stands for: the text a group captured.
pub type Lookup<'a> = dyn Fn(&str) -> Option<String> + 'a;

struct Parser<'a, 'b> {
    text: &'a [u8],
    at: usize,
    lookup: &'b Lookup<'b>,
    /// Names met, for checking a rule when it is loaded.
    names: Vec<String>,
    /// Loading a rule: every name is 1, so only the shape is judged.
    checking: bool,
}

impl Parser<'_, '_> {
    fn skip(&mut self) {
        while self.text.get(self.at).is_some_and(|c| c.is_ascii_whitespace()) {
            self.at += 1;
        }
    }

    fn eat(&mut self, token: &str) -> bool {
        self.skip();
        let found = self.text[self.at..].starts_with(token.as_bytes());
        if found {
            self.at += token.len();
        }
        found
    }

    fn word(&mut self) -> String {
        self.skip();
        let start = self.at;
        while self.text.get(self.at).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
            self.at += 1;
        }
        String::from_utf8_lossy(&self.text[start..self.at]).into_owned()
    }

    /// A name: a word, or `{same:name}`, the text an earlier site bound (`same:name` to the lookup).
    fn name(&mut self) -> String {
        if !self.eat("{same:") {
            return self.word();
        }
        let word = self.word();
        if word.is_empty() || !self.eat("}") {
            return String::new();
        }
        format!("same:{word}")
    }

    fn named(&mut self, name: String, hex: bool) -> Option<i64> {
        self.names.push(name.clone());
        if self.checking {
            return Some(1);
        }
        let text = (self.lookup)(&name)?;
        if hex {
            let text = text.trim();
            let digits = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")).unwrap_or(text);
            i64::from_str_radix(digits, 16).ok()
        } else {
            literal(&text)
        }
    }

    fn primary(&mut self) -> Option<i64> {
        if self.eat("-") {
            return self.primary()?.checked_neg();
        }
        if self.eat("(") {
            let value = self.shift()?;
            return self.eat(")").then_some(value);
        }
        let word = self.name();
        match word.chars().next()? {
            c if c.is_ascii_digit() => literal(&word),
            _ if word == "hex" && self.eat("(") => {
                let name = self.name();
                if name.is_empty() || !self.eat(")") {
                    return None;
                }
                self.named(name, true)
            }
            // how many bits a mask of low ones has (`width(f)` of `0x3F` is 6); any other number has none
            _ if word == "width" && self.eat("(") => {
                let value = self.shift()?;
                if !self.eat(")") {
                    return None;
                }
                if self.checking {
                    return Some(1);
                }
                (value > 0 && value & value.wrapping_add(1) == 0).then(|| i64::from(value.count_ones()))
            }
            // the lookup works the address out: it has the target's listing
            _ if word == "address" && self.eat("(") => {
                let name = self.name();
                if name.is_empty() || !self.eat(")") {
                    return None;
                }
                self.names.push(name.clone());
                if self.checking {
                    return Some(1);
                }
                literal(&(self.lookup)(&format!("address:{name}"))?)
            }
            _ => self.named(word, false),
        }
    }

    fn term(&mut self) -> Option<i64> {
        let mut value = self.primary()?;
        loop {
            if self.eat("*") {
                value = value.checked_mul(self.primary()?)?;
            } else if self.eat("/") {
                let by = self.primary()?;
                if !self.checking && value.checked_rem(by)? != 0 {
                    return None;
                }
                value = value.checked_div(by)?;
            } else if self.eat("%") {
                value = value.checked_rem(self.primary()?)?;
            } else {
                return Some(value);
            }
        }
    }

    fn sum(&mut self) -> Option<i64> {
        let mut value = self.term()?;
        loop {
            if self.eat("+") {
                value = value.checked_add(self.term()?)?;
            } else if self.eat("-") {
                value = value.checked_sub(self.term()?)?;
            } else {
                return Some(value);
            }
        }
    }

    fn shift(&mut self) -> Option<i64> {
        let mut value = self.sum()?;
        while self.eat("<<") {
            let by = self.sum()?;
            value = if self.checking {
                value
            } else {
                value.checked_mul(1_i64.checked_shl(u32::try_from(by).ok().filter(|&b| b < 63)?)?)?
            };
        }
        Some(value)
    }

    fn clause(&mut self) -> Option<bool> {
        let left = self.shift()?;
        for (token, test) in [
            ("==", (|a, b| a == b) as fn(i64, i64) -> bool),
            ("!=", |a, b| a != b),
            ("<=", |a, b| a <= b),
            (">=", |a, b| a >= b),
            ("<", |a, b| a < b),
            (">", |a, b| a > b),
        ] {
            if self.eat(token) {
                return Some(test(left, self.shift()?));
            }
        }
        None
    }

    fn done(&mut self) -> bool {
        self.skip();
        self.at == self.text.len()
    }
}

/// An integer literal, with a sign or without.
fn literal(text: &str) -> Option<i64> {
    let text = text.trim();
    let (negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, text),
    };
    let value = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => text.parse().ok()?,
    };
    Some(if negative { -value } else { value })
}

fn parser<'a, 'b>(text: &'a str, lookup: &'b Lookup<'b>, checking: bool) -> Parser<'a, 'b> {
    Parser { text: text.as_bytes(), at: 0, lookup, names: vec![], checking }
}

/// The value of `expression`, or none when a name is missing or not a number, or a division is uneven.
pub fn value(expression: &str, lookup: &Lookup) -> Option<i64> {
    let mut p = parser(expression, lookup, false);
    let value = p.shift()?;
    p.done().then_some(value)
}

/// Whether every clause of `condition` holds.
pub fn holds(condition: &str, lookup: &Lookup) -> bool {
    let mut p = parser(condition, lookup, false);
    loop {
        if p.clause() != Some(true) {
            return false;
        }
        if !p.eat("&&") {
            return p.done();
        }
    }
}

/// The names `text` uses, when it is a well-formed condition (`condition`) or value.
pub fn names(text: &str, condition: bool) -> Option<Vec<String>> {
    let none = |_: &str| None;
    let mut p = parser(text, &none, true);
    loop {
        if condition {
            p.clause()?;
        } else {
            p.sum()?;
        }
        if !(condition && p.eat("&&")) {
            break;
        }
    }
    p.done().then_some(p.names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shifts_are_looser_than_sums() {
        let groups = |name: &str| (name == "s").then(|| "0x15".to_string());
        assert_eq!(value("(1 << (32 - s)) - 1", &groups), Some(0x7FF));
        assert_eq!(value("1 << 2 + 1", &groups), Some(8));
        assert!(holds("(1 << 3) < 9 && 1 << 3 > 7", &groups));
        assert_eq!(value("1 << 64", &groups), None);
    }

    fn lookup(name: &str) -> Option<String> {
        let value = match name {
            "j0" => "-16",
            "k0" => "-14",
            "s" => "4",
            "end" => "18",
            "base" => "800D5180",
            "off" => "0x1C8",
            "symbol" => "800D5348",
            "odd" => "3",
            "address:sym" => "0x8008B3A4",
            _ => return None,
        };
        Some(value.to_string())
    }

    #[test]
    fn conditions_and_values_over_group_texts() {
        assert!(holds("k0 - j0 == s / 2 && (end - k0) % s == 0 && end > k0", &lookup));
        assert!(holds("hex(symbol) == hex(base) + off", &lookup));
        assert!(!holds("hex(symbol) == hex(base) + 4", &lookup));
        assert!(!holds("odd / 2 == 1", &lookup));
        assert!(!holds("missing == 0", &lookup));
        assert_eq!(value("2 * (end - k0) / s", &lookup), Some(16));
        assert_eq!(value("-j0", &lookup), Some(16));
        assert_eq!(value("odd / 2", &lookup), None);
        assert_eq!(value("address(sym) + 4", &lookup), Some(0x8008B3A8));
        assert_eq!(value("address(base)", &lookup), None);
        assert!(holds("hex(base) - address(sym) > 0", &lookup));
        assert_eq!((value("width(2 * 4 - 1)", &lookup), value("width(6)", &lookup), value("width(0)", &lookup)), (Some(3), None, None));
    }

    #[test]
    fn a_rule_is_checked_without_values() {
        assert_eq!(names("a - b == s / 2 && a > 0", true), Some(vec!["a".into(), "b".into(), "s".into(), "a".into()]));
        assert_eq!(names("hex(a) + 1", false), Some(vec!["a".into()]));
        assert_eq!(names("address(a) + 1", false), Some(vec!["a".into()]));
        assert_eq!(names("address(a", false), None);
        assert_eq!(names("width(a) < 32", true), Some(vec!["a".into()]));
        assert_eq!(names("a - b", true), None);
        assert_eq!(names("a +", false), None);
        assert_eq!(names("a == 1", false), None);
    }
}
