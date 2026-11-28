//! record_slot_rows.py: a fixed-stride table read through byte arithmetic, written as the typed records the original indexed.
//! Left to Python (`None`) where Python would raise (a stride `int(..., 0)` rejects, such as `08`) or the stride
//! does not fit 128 bits.
use super::cs;
use super::csource::blank;
use super::integer_repair_support::edit;
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{grp, int0, lstrip, span, strip, sub};
use super::escape;

const FAMILY: &str = "record_slot_rows";
const LIMIT: usize = 8;
const SIZES: [(&str, u128); 10] =
    [("u8", 1), ("s8", 1), ("char", 1), ("u16", 2), ("s16", 2), ("short", 2), ("u32", 4), ("s32", 4), ("f32", 4), ("int", 4)];
const ONE_BYTE: [&str; 3] = ["u8", "s8", "char"];

type Text = Vec<char>;
type R<T> = Result<T, ()>;

fn size_of(t: &[char]) -> Option<u128> {
    SIZES.iter().find(|(n, _)| cs(n) == t).map(|x| x.1)
}
fn esc(x: &[char]) -> String {
    String::from_iter(escape(x))
}

fn macros(clean: &[char]) -> Vec<Text> {
    let r = re_m(
        r"^[ \t]*#[ \t]*define[ \t]+(\w+)[ \t]*\(\s*(\w+)\s*,\s*(\w+)\s*,\s*(\w+)\s*\)[ \t]*\(\s*\*\s*\(\s*\3\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*\(?\s*\2\s*\)?\s*\+\s*\(?\s*\4\s*\)?\s*\)\s*\)\s*$",
    );
    let mut out = vec![cs("M2C_FIELD")];
    for m in r.find_all(clean) {
        let n = grp(clean, &m, 1).unwrap().to_vec();
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

fn unwrap(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && close_paren(&t, 0) == Some(t.len()) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

fn split(operand: &[char]) -> R<Option<(Text, u128)>> {
    let text = unwrap(operand);
    let Some(hit) = crate::pyre::Regex::new(&cs(r"(.+?)\s*\*\s*(0x[0-9A-Fa-f]+|\d+)\s*\Z"), crate::pyre::DOTALL).unwrap().match_at(&text, 0) else {
        return Ok(None);
    };
    let left = unwrap(grp(&text, &hit, 1).unwrap());
    let count = |c: char| left.iter().filter(|&&x| x == c).count();
    if count('(') != count(')') || re(r"\+\+|--|(?<![=!<>])=(?!=)").search(&left, 0).is_some() || left.is_empty() {
        return Ok(None);
    }
    let stride = int0(grp(&text, &hit, 2).unwrap())?.ok_or(())?;
    Ok(Some((left, stride)))
}

/// (start, stop, type, operand start, operand stop)
fn pointer_plus(clean: &[char], at: usize, name: &[char]) -> Option<(usize, usize, Text, usize, usize)> {
    let lo = at.saturating_sub(80);
    let window = &clean[lo..at];
    let left = re(r"\*\s*(\(?)\s*\(\s*(\w+)\s*\*\s*\)\s*((?:\(\s*char\s*\*\s*\)\s*|\(\s*)+)$").search(window, 0)?;
    let right = re(r"\s*(\)*)\s*\+\s*").match_at(clean, at + name.len())?;
    let casts = sub(&re(r"\(\s*char\s*\*\s*\)"), &[], grp(window, &left, 3).unwrap(), 0);
    let opened = casts.iter().filter(|&&c| c != ' ' && c != '\n').count();
    let rs = grp(clean, &right, 1).unwrap().len();
    if rs + 1 != opened {
        return None;
    }
    let (mut depth, mut pos) = (0i64, right[1].unwrap());
    loop {
        if pos >= clean.len() {
            return None;
        }
        if clean[pos] == '(' {
            depth += 1;
        } else if clean[pos] == ')' {
            if depth == 0 {
                break;
            }
            depth -= 1;
        }
        pos += 1;
    }
    let mut stop = pos + 1;
    if left[3] != left[2] {
        if clean.get(stop) != Some(&')') {
            return None;
        }
        stop += 1;
    }
    Some((lo + left[0].unwrap(), stop, grp(window, &left, 2).unwrap().to_vec(), right[1].unwrap(), pos))
}

type Use = (usize, usize, Text, u128, Text);

fn keep(found: &mut Vec<Use>, taken: &mut Vec<(usize, usize)>, start: usize, stop: usize, operand: &[char], typ: &[char]) -> R<bool> {
    let Some((left, stride)) = split(operand)? else { return Ok(false) };
    let Some(size) = size_of(typ) else { return Ok(false) };
    if size >= stride || stride % size != 0 {
        return Ok(false);
    }
    found.push((start, stop, left, stride, typ.to_vec()));
    taken.push((start, stop));
    Ok(true)
}

fn accesses(source: &[char], clean: &[char], table: &[char], kind: &[char], decl: (usize, usize), macs: &[Text]) -> R<Option<Vec<Use>>> {
    let mut found: Vec<Use> = vec![];
    let mut taken: Vec<(usize, usize)> = vec![];
    let name = esc(table);
    let alts: Vec<String> = macs.iter().map(|m| esc(m)).collect();
    let mre = re(&format!(r"\b(?:{})\s*\(\s*{name}\s*,\s*(\w+)\s*,", alts.join("|")));
    for hit in mre.find_all(clean) {
        let (hs, he) = span(&hit, 0);
        let paren = (hs..clean.len()).find(|&i| clean[i] == '(').ok_or(())?;
        let Some(stop) = close_paren(clean, paren) else { return Ok(None) };
        if !keep(&mut found, &mut taken, hs, stop, slice(source, he, stop - 1), grp(clean, &hit, 1).unwrap())? {
            return Ok(None);
        }
    }
    let word = re(&format!(r"\b{name}\b"));
    for mention in word.find_all(clean) {
        let (ms, me) = span(&mention, 0);
        if (decl.0 <= ms && ms < decl.1) || taken.iter().any(|&(a, b)| a <= ms && ms < b) {
            continue;
        }
        let plus = pointer_plus(clean, ms, table);
        if let Some(p) = &plus {
            if !keep(&mut found, &mut taken, p.0, p.1, slice(source, p.3, p.4), &p.2)? {
                return Ok(None);
            }
        }
        if plus.is_none() && ONE_BYTE.iter().any(|k| cs(k) == kind) && lstrip(slice_from(clean, me)).first() == Some(&'[') {
            let bracket = (me..clean.len()).find(|&i| clean[i] == '[').ok_or(())?;
            let Some(stop) = close(clean, bracket, '[', ']') else { return Ok(None) };
            if !keep(&mut found, &mut taken, ms, stop, slice(source, bracket + 1, stop - 1), kind)? {
                return Ok(None);
            }
        }
    }
    let covered = word
        .find_all(clean)
        .iter()
        .map(|m| m[0].unwrap())
        .filter(|&m| !(decl.0 <= m && m < decl.1))
        .all(|m| taken.iter().any(|&(a, b)| a <= m && m < b));
    if found.is_empty() || !covered {
        return Ok(None);
    }
    let mut strides: Vec<u128> = found.iter().map(|u| u.3).collect();
    strides.dedup();
    strides.sort();
    strides.dedup();
    let mut types: Vec<&Text> = found.iter().map(|u| &u.4).collect();
    types.sort();
    types.dedup();
    if strides.len() == 1 && types.len() == 1 { Ok(Some(found)) } else { Ok(None) }
}

fn run(source: &[char]) -> R<Vec<(String, Text)>> {
    let clean = blank(source);
    let macs = macros(&clean);
    let kinds: Vec<&str> = SIZES.iter().map(|x| x.0).collect();
    let decl_re = re_m(&format!(
        r"^[ \t]*extern[ \t]+({})[ \t]+([A-Za-z_]\w*)[ \t]*(?:\[[ \t]*(?:0[xX][0-9a-fA-F]+|\d*)[ \t]*\])?[ \t]*;[ \t]*$",
        kinds.join("|")
    ));
    let mut children: Vec<Vec<Edit>> = vec![];
    for decl in decl_re.find_all(&clean) {
        let (kind, table) = (grp(&clean, &decl, 1).unwrap().to_vec(), grp(&clean, &decl, 2).unwrap().to_vec());
        let Some(uses) = accesses(source, &clean, &table, &kind, span(&decl, 0), &macs)? else { continue };
        let (stride, typ) = (uses[0].3, uses[0].4.clone());
        let pad = stride - size_of(&typ).unwrap();
        let row = cs(&format!("Row_{}", String::from_iter(&table)));
        let mut record = cs("typedef struct { ");
        record.extend_from_slice(&typ);
        record.extend(cs(&format!(" f0; u8 pad[{pad}]; }} ")));
        record.extend_from_slice(&row);
        record.extend(cs(";\nextern "));
        record.extend_from_slice(&row);
        record.push(' ');
        record.extend_from_slice(&table);
        record.extend(cs("[];"));
        let mut edits: Vec<Edit> = vec![];
        for (a, b, index, _, _) in &uses {
            let mut t = table.clone();
            t.push('[');
            t.extend_from_slice(index);
            t.extend(cs("].f0"));
            edits.push((*a, *b, t));
        }
        let (ds, de) = span(&decl, 0);
        edits.push((ds, de, record));
        children.push(edits);
    }
    if children.is_empty() {
        return Ok(vec![]);
    }
    let mut result: Vec<Text> = children.iter().take(LIMIT).map(|e| edit(source, e)).collect();
    if children.len() > 1 {
        let all: Vec<Edit> = children.iter().flatten().cloned().collect();
        result.push(edit(source, &all));
    }
    Ok(result.into_iter().filter(|t| t != source).map(|t| (FAMILY.to_string(), t)).collect())
}

/// `variants(source, name)` (the name is unused by the Python too); `None`: the Python would raise.
pub fn variants(source: &[char]) -> Option<Vec<(String, Text)>> {
    run(source).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_slot_rows.variants" => Some(match variants(&text(a[0])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])),
        }),
        _ => None,
    }
}
