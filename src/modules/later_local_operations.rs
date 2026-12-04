//! later_local_operations.py: small scalar assignment shapes with explicit arithmetic and return contracts.
//!
//! The two callbacks Python takes (`operand_type`, `resolve`) are closures `Fn(&[char]) -> Option<(bits, signed)>`: the
//! scalar answer for a type spelling (`parse`) or for an operand name (`subtotal_type`); the caller in `later_local_repairs`
//! supplies them (`integer_abi.scalar(...)`, or the flow-based `operand_type`).
//! `subtotal_type` returns the outer `None` where Python raises (`old_type` is `None` at the final `old_type[1]`) or a literal
//! does not fit an `i128`: keep the Python.
use super::csource::blank;
use super::integer_repair_support::{integer, split_args, IDENT, NUMBER};
use super::pattern_repairs::{group, re};
use super::escape;

type Text = Vec<char>;
pub type Scalar = Option<(u32, bool)>;

const OPS: &str = r"(?:<<|>>|[+\-&|^])";

/// The Python dataclass `Assignment`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    pub name: Text,
    pub compound: Text,
    pub expression: Text,
    pub operator: Text,
    pub left: Text,
    pub right: Text,
    pub call_type: Scalar,
}

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `parse(text, context, operand_type)`: `operand_type` is called as `operand_type(type_spelling, True)`.
pub fn parse(text: &[char], context: &[char], operand_type: &dyn Fn(&[char]) -> Scalar) -> Option<Assignment> {
    let context = blank(context);
    let assign = r"(\+=|-=|&=|\|=|\^=|<<=|>>=|=)";
    let binary = re(&format!(r"\s*({IDENT})\s*{assign}\s*({IDENT})\s*({OPS})\s*({IDENT}|{NUMBER})\s*;\s*\Z"));
    if let Some(m) = binary.match_at(text, 0) {
        let g = |k| group(text, &m, k).to_vec();
        let (name, compound, left, operator, right) = (g(1), g(2), g(3), g(4), g(5));
        let mut expression = left.clone();
        expression.push(' ');
        expression.extend_from_slice(&operator);
        expression.push(' ');
        expression.extend_from_slice(&right);
        return Some(Assignment { name, compound, expression, operator, left, right, call_type: None });
    }
    let simple = re(&format!(r"\s*({IDENT})\s*{assign}\s*({IDENT}|{NUMBER})\s*;\s*\Z"));
    if let Some(m) = simple.match_at(text, 0) {
        let (name, compound, left) = (group(text, &m, 1).to_vec(), group(text, &m, 2).to_vec(), group(text, &m, 3).to_vec());
        if compound == chars("=") {
            return None;
        }
        return Some(Assignment { name, compound, expression: left.clone(), operator: vec![], left, right: vec![], call_type: None });
    }
    let call = re(&format!(r"\s*({IDENT})\s*=\s*({IDENT})\s*\(([^;{{}}]*)\)\s*;\s*\Z"));
    let m = call.match_at(text, 0)?;
    let (target, callee, args) = (group(text, &m, 1).to_vec(), group(text, &m, 2).to_vec(), group(text, &m, 3).to_vec());
    let returns = re(&format!(
        r"\b(?:extern\s+)?([A-Za-z_][A-Za-z_0-9\s*]*?)\s+{}\s*\(([^;{{}}]*)\)\s*;",
        escape(&callee).iter().collect::<String>()
    ))
    .find_all(&context);
    if returns.iter().any(|r| group(&context, r, 2).windows(3).any(|w| w == ['.', '.', '.'])) {
        return None;
    }
    let types: Vec<Scalar> = returns.iter().map(|r| operand_type(group(&context, r, 1))).collect();
    if types.is_empty() || types[0].is_none() || !types.iter().all(|t| *t == types[0]) {
        return None;
    }
    for (a, b) in split_args(&args) {
        let arg = super::csource::strip(&args[a..b]);
        let whole = re(&format!(r"{IDENT}\Z"));
        if whole.match_at(arg, 0).is_none() {
            return None;
        }
    }
    let mut expression = callee.clone();
    expression.push('(');
    expression.extend_from_slice(&args);
    expression.push(')');
    Some(Assignment { name: target, compound: chars("="), expression, operator: chars("call"), left: vec![], right: vec![], call_type: types[0] })
}

/// `subtotal_type(assignment, old_type, resolve, spelling)`: the type text to use, `Some(None)` for Python's `None`.
pub fn subtotal_type(a: &Assignment, old_type: Scalar, resolve: &dyn Fn(&[char]) -> Scalar, spelling: &[char]) -> Option<Option<Text>> {
    if a.operator == chars("call") {
        return Some(if a.call_type == old_type { Some(spelling.to_vec()) } else { None });
    }
    let number = re(&format!(r"{NUMBER}\Z"));
    let scalar = |value: &[char]| -> Option<Scalar> {
        if number.match_at(value, 0).is_some() {
            let mut end = value.len();
            while end > 0 && matches!(value[end - 1], 'u' | 'U' | 'l' | 'L') {
                end -= 1;
            }
            let digits = &value[..end];
            let suffix: String = value[end..].iter().collect::<String>().to_lowercase();
            let n = integer(value)?;
            let hex = digits.len() >= 2 && digits[1].to_ascii_lowercase() == 'x';
            if suffix.matches('l').count() > 1 || n > 0xFFFF_FFFF || (n > 0x7FFF_FFFF && !suffix.contains('u') && !hex) {
                return Some(None);
            }
            return Some(Some((32, !(suffix.contains('u') || n > 0x7FFF_FFFF))));
        }
        Some(resolve(value))
    };
    let left = scalar(&a.left)?;
    let right = if a.right.is_empty() { left } else { scalar(&a.right)? };
    if [left, right].iter().any(|t| t.is_none() || t.unwrap().0 > 32) {
        return Some(None);
    }
    let shifts = |t: &Text| *t == chars("<<") || *t == chars(">>");
    if shifts(&a.operator) || a.compound == chars("<<=") || a.compound == chars(">>=") {
        let mut bad = !shifts(&a.operator) || number.match_at(&a.right, 0).is_none();
        if !bad {
            let n = integer(&a.right)?;
            bad = !(0..32).contains(&n) || left != Some((32, false)) || old_type != Some((32, false)) || a.compound != chars("=");
        }
        if bad {
            return Some(None);
        }
    }
    let old = old_type?;
    Some(Some(if old.1 && (left == Some((32, false)) || right == Some((32, false))) { chars("unsigned int") } else { spelling.to_vec() }))
}

/// Stand-ins the differential test uses for the Python callbacks (tests/modgen/later_local_operations.py has the same tables).
fn standin_type(t: &[char]) -> Scalar {
    let joined = t.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    match joined.as_str() {
        "int" | "s32" => Some((32, true)),
        "u32" | "unsigned int" => Some((32, false)),
        "u8" => Some((8, false)),
        "s16" => Some((16, true)),
        "s64" => Some((64, true)),
        _ => None,
    }
}

fn standin_name(t: &[char]) -> Scalar {
    match t.iter().collect::<String>().as_str() {
        "a" => Some((32, false)),
        "b" => Some((32, true)),
        "c" => Some((16, false)),
        "d" => Some((64, true)),
        _ => None,
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "later_local_operations.parse" => {
            Some(match parse(&text(a[0]), &text(a[1]), &standin_type) {
                None => "none".into(),
                Some(x) => tuple(&[
                    s(&x.name),
                    s(&x.compound),
                    s(&x.expression),
                    s(&x.operator),
                    s(&x.left),
                    s(&x.right),
                    match x.call_type {
                        None => "none".into(),
                        Some((bits, signed)) => tuple(&[bits.to_string(), b(signed)]),
                    },
                ]),
            })
        }
        "later_local_operations.subtotal_type" => {
            // arguments: name, compound, expression, operator, left, right, call bits (0: None), call signed, old bits (0: None), old signed, spelling
            let sc = |bits: &str, signed: &str| -> Scalar { if int(bits) == 0 { None } else { Some((int(bits) as u32, boolean(signed))) } };
            let asg = Assignment {
                name: text(a[0]),
                compound: text(a[1]),
                expression: text(a[2]),
                operator: text(a[3]),
                left: text(a[4]),
                right: text(a[5]),
                call_type: sc(a[6], a[7]),
            };
            Some(match subtotal_type(&asg, sc(a[8], a[9]), &standin_name, &text(a[10])) {
                None => "ni".into(),
                Some(None) => "none".into(),
                Some(Some(t)) => s(&t),
            })
        }
        _ => None,
    }
}
