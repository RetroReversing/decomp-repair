//! mips_templates.py: small, deliberately narrow MIPS leaf templates.
use std::collections::HashMap;

/// A parsed JSON value, as far as the module reads it: integers and lists; everything else is `Other`.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Int(i128),
    List(Vec<Json>),
    Other,
}

struct P<'a> {
    t: &'a [char],
    i: usize,
}

impl<'a> P<'a> {
    fn ws(&mut self) {
        while self.i < self.t.len() && matches!(self.t[self.i], ' ' | '\t' | '\n' | '\r') {
            self.i += 1;
        }
    }
    fn lit(&mut self, s: &str) -> bool {
        let n = s.chars().count();
        if self.t.len() >= self.i + n && self.t[self.i..self.i + n].iter().copied().eq(s.chars()) {
            self.i += n;
            true
        } else {
            false
        }
    }
    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > 50 {
            return None;
        }
        self.ws();
        let c = *self.t.get(self.i)?;
        match c {
            '[' => {
                self.i += 1;
                let mut v = vec![];
                self.ws();
                if self.t.get(self.i) == Some(&']') {
                    self.i += 1;
                    return Some(Json::List(v));
                }
                loop {
                    v.push(self.value(depth + 1)?);
                    self.ws();
                    match self.t.get(self.i)? {
                        ',' => self.i += 1,
                        ']' => {
                            self.i += 1;
                            return Some(Json::List(v));
                        }
                        _ => return None,
                    }
                }
            }
            '{' => {
                self.i += 1;
                self.ws();
                if self.t.get(self.i) == Some(&'}') {
                    self.i += 1;
                    return Some(Json::Other);
                }
                loop {
                    self.ws();
                    self.string()?;
                    self.ws();
                    if self.t.get(self.i)? != &':' {
                        return None;
                    }
                    self.i += 1;
                    self.value(depth + 1)?;
                    self.ws();
                    match self.t.get(self.i)? {
                        ',' => self.i += 1,
                        '}' => {
                            self.i += 1;
                            return Some(Json::Other);
                        }
                        _ => return None,
                    }
                }
            }
            '"' => {
                self.string()?;
                Some(Json::Other)
            }
            't' => self.lit("true").then_some(Json::Other),
            'f' => self.lit("false").then_some(Json::Other),
            'n' => self.lit("null").then_some(Json::Other),
            '-' | '0'..='9' => {
                let start = self.i;
                if c == '-' {
                    self.i += 1;
                }
                let ds = self.i;
                while self.i < self.t.len() && self.t[self.i].is_ascii_digit() {
                    self.i += 1;
                }
                let digits = &self.t[ds..self.i];
                if digits.is_empty() || (digits.len() > 1 && digits[0] == '0') {
                    return None;
                }
                if matches!(self.t.get(self.i), Some('.') | Some('e') | Some('E')) {
                    return None; // a float: not read here
                }
                if digits.len() > 30 {
                    return None;
                }
                let s: String = self.t[start..self.i].iter().collect();
                s.parse::<i128>().ok().map(Json::Int)
            }
            _ => None,
        }
    }
    fn string(&mut self) -> Option<()> {
        if self.t.get(self.i)? != &'"' {
            return None;
        }
        self.i += 1;
        loop {
            let c = *self.t.get(self.i)?;
            self.i += 1;
            match c {
                '"' => return Some(()),
                '\\' => {
                    let e = *self.t.get(self.i)?;
                    self.i += 1;
                    match e {
                        '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't' => {}
                        'u' => {
                            for _ in 0..4 {
                                if !self.t.get(self.i)?.is_ascii_hexdigit() {
                                    return None;
                                }
                                self.i += 1;
                            }
                        }
                        _ => return None,
                    }
                }
                c if (c as u32) < 0x20 => return None,
                _ => {}
            }
        }
    }
}

pub fn parse_json(t: &[char]) -> Option<Json> {
    let mut p = P { t, i: 0 };
    let v = p.value(0)?;
    p.ws();
    (p.i == t.len()).then_some(v)
}

fn word_to_s(v: i128) -> String {
    v.to_string()
}

/// `candidates(fn, big, symbols=None)` with `fn` given as its fields. `None`: Python raises or reads the JSON in a way
/// this port does not (floats, a malformed `relocs`, a relocation row that is not a list of integers).
pub fn candidates(target: Option<&[u8]>, relocs: Option<&[char]>, vram: Option<i128>, name: &[char], big: bool, symbols: Option<&HashMap<i128, Vec<char>>>) -> Option<Vec<String>> {
    let code = target.unwrap_or(&[]);
    if !(8..=32).contains(&code.len()) || code.len() % 4 != 0 {
        return Some(vec![]);
    }
    let words: Vec<u32> = code.chunks(4).map(|c| if big { u32::from_be_bytes([c[0], c[1], c[2], c[3]]) } else { u32::from_le_bytes([c[0], c[1], c[2], c[3]]) }).collect();
    let rtext: Vec<char> = match relocs {
        Some(r) if !r.is_empty() => r.to_vec(),
        _ => "[]".chars().collect(),
    };
    let relocs = match parse_json(&rtext)? {
        Json::List(l) => l,
        _ => return None,
    };
    let name_s: String = name.iter().collect();
    if words.len() == 2 && words[0] >> 26 == 2 && words[1] == 0 {
        let mut address = (((vram.unwrap_or(0)) + 4) & 0xf0000000) | (((words[0] & 0x3ffffff) as i128) << 2);
        if !relocs.is_empty() {
            if relocs.len() != 1 {
                return Some(vec![]);
            }
            let Json::List(row) = &relocs[0] else { return None };
            let head: Vec<&Json> = row.iter().take(2).collect();
            if head.iter().any(|j| !matches!(j, Json::Int(_))) {
                return None;
            }
            if head.len() != 2 || head[0] != &Json::Int(0) || head[1] != &Json::Int(4) {
                return Some(vec![]);
            }
            match row.get(2) {
                Some(Json::Int(a)) => address = *a,
                _ => return None,
            }
        }
        if let Some(callee) = symbols.and_then(|m| m.get(&address)) {
            let callee_s: String = callee.iter().collect();
            if !callee.is_empty() && callee != name {
                return Some(vec![format!(
                    "extern int {callee_s}(int, int, int, int);\nint {name_s}(int a, int b, int c, int d) {{ return {callee_s}(a,b,c,d); }}"
                )]);
            }
        }
    }
    if !relocs.is_empty() {
        return Some(vec![]);
    }
    if words.iter().filter(|&&w| w == 0x03e00008).count() != 1 {
        return Some(vec![]);
    }
    let jump = words.iter().position(|&w| w == 0x03e00008).unwrap();
    if jump + 1 >= words.len() || words[(jump + 2).min(words.len())..].iter().any(|&w| w != 0) {
        return Some(vec![]);
    }
    let ops: Vec<u32> = words.iter().copied().filter(|&w| w != 0 && w != 0x03e00008).collect();
    if ops.is_empty() {
        return Some(vec![format!("void {name_s}(void) {{}}")]);
    }
    if ops.len() != 1 {
        return Some(vec![]);
    }
    let word = ops[0];
    let (op, rs, rt, rd, funct) = (word >> 26, (word >> 21) & 31, (word >> 16) & 31, (word >> 11) & 31, word & 63);
    let immediate = word & 65535;
    let signed = if immediate < 32768 { immediate as i64 } else { immediate as i64 - 65536 };
    let arg = |r: u32| -> Option<&'static str> {
        match r {
            0 => Some("0"),
            4 => Some("a"),
            5 => Some("b"),
            6 => Some("c"),
            7 => Some("d"),
            _ => None,
        }
    };
    let mut expression: Option<String> = None;
    if rt == 2 {
        if let Some(a) = arg(rs) {
            expression = match op {
                9 => Some(format!("{a} + ({signed})")),
                13 => Some(format!("{a} | {immediate}U")),
                10 => Some(format!("(int){a} < {signed}")),
                11 => Some(format!("{a} < (unsigned int)({signed})")),
                _ => None,
            };
        }
    }
    if op == 0 && rd == 2 && (word >> 6) & 31 == 0 {
        if let (Some(x), Some(y)) = (arg(rs), arg(rt)) {
            let operator = match funct {
                33 => Some('+'),
                35 => Some('-'),
                36 => Some('&'),
                37 => Some('|'),
                38 => Some('^'),
                _ => None,
            };
            if let Some(o) = operator {
                expression = Some(format!("{x} {o} {y}"));
            }
        }
    }
    if let Some(e) = expression {
        return Some(vec![format!("unsigned int {name_s}(unsigned int a, unsigned int b, unsigned int c, unsigned int d) {{ return {e}; }}")]);
    }
    let load = match op {
        32 => Some("signed char"),
        36 => Some("unsigned char"),
        33 => Some("short"),
        37 => Some("unsigned short"),
        35 => Some("int"),
        _ => None,
    };
    if let (4, 2, Some(ty)) = (rs, rt, load) {
        return Some(vec![format!("int {name_s}(char *p) {{ return *({ty} *)(p + ({signed})); }}")]);
    }
    let store = match op {
        40 => Some("char"),
        41 => Some("short"),
        43 => Some("int"),
        _ => None,
    };
    if let (4, 5, Some(ty)) = (rs, rt, store) {
        return Some(vec![format!("void {name_s}(char *p, int value) {{ *({ty} *)(p + ({signed})) = value; }}")]);
    }
    let _ = word_to_s;
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_templates.candidates" => {
            let mut target = None;
            let mut relocs = None;
            let mut vram = None;
            let mut fname: Vec<char> = vec![];
            for pair in items(a[0]) {
                let kv = items(pair);
                let key: String = text(kv[0]).iter().collect();
                match key.as_str() {
                    "target" if kv[1] != "none" => target = Some(items(kv[1]).iter().map(|v| v.parse::<u8>().unwrap()).collect::<Vec<u8>>()),
                    "relocs" if kv[1] != "none" => relocs = Some(text(kv[1])),
                    "vram" if kv[1] != "none" => vram = Some(int(kv[1]) as i128),
                    "name" => fname = text(kv[1]),
                    _ => {}
                }
            }
            let symbols = if a[2] == "none" {
                None
            } else {
                Some(items(a[2]).iter().map(|p| { let kv = items(p); (int(kv[0]) as i128, text(kv[1])) }).collect::<HashMap<_, _>>())
            };
            Some(match candidates(target.as_deref(), relocs.as_deref(), vram, &fname, boolean(a[1]), symbols.as_ref()) {
                None => "ni".into(),
                Some(r) => list(&r, |x| s(&x.chars().collect::<Vec<_>>())),
            })
        }
        _ => None,
    }
}
