//! strided_element_record.py: rewrite `(char *) &D + i * K` byte-strided fields into a record array `D[i].mOFF`.
//! Returns `None` (`"ni"`) only when `int(..., 0)` raises `ValueError` in Python (e.g. octal `010` or >4300 decimal digits).
use super::cs;
use super::csource::{blank, decimal_value, find, strip};
use super::integer_repair_support::{split_args, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m, slice, splice, Edit};
use super::wave10_p_util::{fm, gn, gno};
use super::wave3_m_util::find_sub;
use crate::pyre::Regex;
use crate::unicode::isdecimal;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "strided_element_record";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}

fn size_of(kind: &str) -> Option<u32> {
    match kind {
        "s8" | "u8" | "M2C_UNK8" => Some(1),
        "s16" | "u16" | "M2C_UNK16" => Some(2),
        "s32" | "u32" | "f32" | "M2C_UNK" => Some(4),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BigUint {
    // Little-endian base-2^32 limbs
    limbs: Vec<u32>,
}

impl BigUint {
    fn from_u32(v: u32) -> Self {
        if v == 0 {
            Self { limbs: vec![] }
        } else {
            Self { limbs: vec![v] }
        }
    }
    fn trim(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }
    fn add_mul(&mut self, base: u32, add: u32) {
        let mut carry = add as u64;
        for limb in &mut self.limbs {
            let v = (*limb as u64) * (base as u64) + carry;
            *limb = v as u32;
            carry = v >> 32;
        }
        if carry > 0 {
            self.limbs.push(carry as u32);
        }
    }
    fn parse_py_int0(chars: &[char]) -> Result<Self, ()> {
        if chars.is_empty() {
            return Err(());
        }
        let is_hex = chars.len() >= 2 && chars[0] == '0' && (chars[1] == 'x' || chars[1] == 'X');
        let mut out = BigUint::from_u32(0);
        if is_hex {
            if chars.len() == 2 {
                return Err(());
            }
            for &c in &chars[2..] {
                let d = c.to_digit(16).ok_or(())?;
                out.add_mul(16, d);
            }
            return Ok(out);
        }
        if chars.len() > 4300 {
            return Err(());
        }
        for &c in chars {
            if !isdecimal(c) {
                return Err(());
            }
        }
        if chars.len() > 1
            && decimal_value(chars[0]) == 0
            && chars.iter().any(|&c| decimal_value(c) != 0)
        {
            return Err(());
        }
        for &c in chars {
            out.add_mul(10, decimal_value(c));
        }
        Ok(out)
    }
    fn add_u32(&self, rhs: u32) -> Self {
        let mut res = self.clone();
        res.add_mul(1, rhs);
        res
    }
    fn sub(&self, rhs: &Self) -> Self {
        let mut out = self.limbs.clone();
        let mut borrow: i64 = 0;
        for i in 0..out.len() {
            let a = out[i] as i64;
            let b = rhs.limbs.get(i).copied().unwrap_or(0) as i64;
            let mut d = a - b - borrow;
            if d < 0 {
                d += 1i64 << 32;
                borrow = 1;
            } else {
                borrow = 0;
            }
            out[i] = d as u32;
        }
        let mut r = Self { limbs: out };
        r.trim();
        r
    }
    fn mod_u32(&self, m: u32) -> u32 {
        let mut rem: u64 = 0;
        for &limb in self.limbs.iter().rev() {
            rem = ((rem << 32) | (limb as u64)) % (m as u64);
        }
        rem as u32
    }
    fn to_hex_upper(&self) -> String {
        if self.limbs.is_empty() {
            return "0".to_string();
        }
        let mut s = format!("{:X}", self.limbs.last().unwrap());
        for &limb in self.limbs[..self.limbs.len() - 1].iter().rev() {
            s.push_str(&format!("{:08X}", limb));
        }
        s
    }
}

impl Ord for BigUint {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.limbs
            .len()
            .cmp(&other.limbs.len())
            .then_with(|| self.limbs.iter().rev().cmp(other.limbs.iter().rev()))
    }
}

impl PartialOrd for BigUint {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

fn sum_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"\(\s*\(\s*(?:char|s8|u8)\s*\*\s*\)\s*(?:\(\s*&\s*(?P<a>{IDENT})\s*\)|(?&)\s*(?P<b>{IDENT}))\s*\+\s*(?P<index>{IDENT})\s*\*\s*(?P<stride>{NUMBER})\s*\)"
        ))
    })
}
fn sum_full_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        fm(
            &format!(
                r"\(\s*\(\s*(?:char|s8|u8)\s*\*\s*\)\s*(?:\(\s*&\s*(?P<a>{IDENT})\s*\)|(?&)\s*(?P<b>{IDENT}))\s*\+\s*(?P<index>{IDENT})\s*\*\s*(?P<stride>{NUMBER})\s*\)"
            ),
            0,
        )
    })
}
fn field_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bM2C_FIELD\s*\("))
}
fn kind_full_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| fm(r"\s*(\w+)\s*\*\s*", 0))
}
fn num_full_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| fm(NUMBER, 0))
}

fn record(
    clean: &[char],
    span: (usize, usize),
    symbol: &[char],
    sums: &[Vec<Option<usize>>],
) -> Result<Option<Vec<Edit>>, ()> {
    let esc_sym = esc(symbol);
    let sym_str = st(symbol);
    let decl_re = re_m(&format!(
        r"^[ \t]*extern[ \t]+(?:s8|u8|s16|u16|s32|u32|f32|M2C_UNK16|M2C_UNK8|M2C_UNK)[ \t]+{esc_sym}[ \t]*(?:\[\s*\])?[ \t]*;[ \t]*\n"
    ));
    let Some(declared) = decl_re.search(clean, 0) else {
        return Ok(None);
    };
    let s_re = sum_re();
    let mut pairs: BTreeSet<(Text, BigUint)> = BTreeSet::new();
    let mut first_index: Option<Text> = None;
    let mut first_stride: Option<BigUint> = None;
    for s in sums {
        let idx = gn(clean, s, s_re, "index");
        let stride = BigUint::parse_py_int0(&gn(clean, s, s_re, "stride"))?;
        if first_index.is_none() {
            first_index = Some(idx.clone());
            first_stride = Some(stride.clone());
        }
        pairs.insert((idx, stride));
    }
    if pairs.len() != 1 {
        return Ok(None);
    }
    let index = st(&first_index.unwrap());
    let stride = first_stride.unwrap();
    let sym_use_re = re(&format!(r"(?<![\w.>]){esc_sym}(?!\w)"));
    let inside = sym_use_re.find_all(slice(clean, span.0, span.1));
    let decl_s = declared[0].unwrap();
    let decl_e = declared[1].unwrap();
    if inside.len() != sums.len()
        || sym_use_re
            .find_all(slice(clean, 0, span.0))
            .iter()
            .any(|u| {
                let p = u[0].unwrap();
                p < decl_s || p >= decl_e
            })
    {
        return Ok(None);
    }

    let f_re = field_re();
    let sf_re = sum_full_re();
    let kf_re = kind_full_re();
    let nf_re = num_full_re();
    let mut members: BTreeMap<BigUint, (&'static str, u32)> = BTreeMap::new();
    let mut edits: Vec<Edit> = vec![];
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    for hit in finditer(f_re, clean, span.0, span.1) {
        let hit_start = hit[0].unwrap();
        let hit_end = hit[1].unwrap();
        let Some(end) = close(clean, hit_end - 1, '(', ')') else {
            return Ok(None);
        };
        let args = split_args(slice(clean, hit_end, end - 1));
        if args.len() != 3 {
            continue;
        }
        let base = strip(slice(clean, hit_end + args[0].0, hit_end + args[0].1));
        let Some(found) = sf_re.match_at(base, 0) else {
            continue;
        };
        let found_sym = gno(base, &found, sf_re, "a")
            .or_else(|| gno(base, &found, sf_re, "b"))
            .unwrap();
        if found_sym != symbol {
            continue;
        }
        let arg1 = slice(clean, hit_end + args[1].0, hit_end + args[1].1);
        let kind_m = kf_re.match_at(arg1, 0);
        let offset = strip(slice(clean, hit_end + args[2].0, hit_end + args[2].1));
        let kind_str = kind_m.as_ref().map(|m| st(&arg1[m[2].unwrap()..m[3].unwrap()]));
        let kind_info = kind_str.as_deref().and_then(|k| {
            let static_name = match k {
                "s8" => "s8",
                "u8" => "u8",
                "s16" => "s16",
                "u16" => "u16",
                "s32" => "s32",
                "u32" => "u32",
                "f32" => "f32",
                "M2C_UNK" => "M2C_UNK",
                "M2C_UNK8" => "M2C_UNK8",
                "M2C_UNK16" => "M2C_UNK16",
                _ => return None,
            };
            size_of(static_name).map(|sz| (static_name, sz))
        });
        if kind_info.is_none() || nf_re.match_at(offset, 0).is_none() {
            return Ok(None);
        }
        let (kind_name, size) = kind_info.unwrap();
        let at = BigUint::parse_py_int0(offset)?;
        if at.mod_u32(size) != 0 || at.add_u32(size) > stride {
            return Ok(None);
        }
        match members.get(&at) {
            Some(&prev) if prev != (kind_name, size) => return Ok(None),
            None => {
                members.insert(at.clone(), (kind_name, size));
            }
            _ => {}
        }
        edits.push((
            hit_start,
            end,
            cs(&format!("{sym_str}[{index}].m{}", at.to_hex_upper())),
        ));
        if let Some(pos) = find_sub(&clean[..end], symbol, hit_end) {
            taken.insert(pos);
        }
    }
    if members.is_empty() {
        return Ok(None);
    }
    for found in sums {
        let fs = found[0].unwrap();
        let fe = found[1].unwrap();
        let pos = fs + find_sub(&clean[fs..fe], symbol, 0).unwrap();
        if !taken.contains(&pos) {
            edits.push((fs, fe, cs(&format!("((void *) &{sym_str}[{index}])"))));
        }
    }
    let mut lines: Vec<String> = vec![];
    let mut at = BigUint::from_u32(0);
    for (offset, &(kind, size)) in &members {
        if offset < &at {
            return Ok(None);
        }
        if offset > &at {
            let diff = offset.sub(&at);
            lines.push(format!(
                "    char pad{}[0x{}];",
                at.to_hex_upper(),
                diff.to_hex_upper()
            ));
        }
        lines.push(format!("    {kind} m{};", offset.to_hex_upper()));
        at = offset.add_u32(size);
    }
    if stride > at {
        let diff = stride.sub(&at);
        lines.push(format!(
            "    char pad{}[0x{}];",
            at.to_hex_upper(),
            diff.to_hex_upper()
        ));
    }
    let tag = format!("__repair_element_{sym_str}");
    let text = format!(
        "typedef struct {{\n{}\n}} {tag};\nextern {tag} {sym_str}[];\n",
        lines.join("\n")
    );
    edits.push((decl_s, decl_e, cs(&text)));
    Ok(Some(edits))
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else {
        return Some(vec![]);
    };
    let clean = blank(source);
    let s_re = sum_re();
    let mut by_symbol: Vec<(Text, Vec<Vec<Option<usize>>>)> = vec![];
    for hit in finditer(s_re, &clean, span.0, span.1) {
        let sym = gno(&clean, &hit, s_re, "a")
            .or_else(|| gno(&clean, &hit, s_re, "b"))
            .unwrap();
        if let Some((_, list)) = by_symbol.iter_mut().find(|(s, _)| s == &sym) {
            list.push(hit);
        } else {
            by_symbol.push((sym, vec![hit]));
        }
    }
    let mut edits: Vec<Edit> = vec![];
    for (symbol, sums) in by_symbol {
        if let Some(found) = record(&clean, span, &symbol, &sums).ok()? {
            edits.extend(found);
        }
    }
    if edits.is_empty() {
        return Some(vec![]);
    }
    edits.sort_by(|a, b| b.cmp(a));
    let text = splice(source.to_vec(), &edits);
    Some(vec![(FAMILY.to_string(), text)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "strided_element_record.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
