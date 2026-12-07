//! mips_local_storage.py: small complete-row MIPS stack/register residuals.
//! `read` takes rows of (mark, left, right). A row of the wrong shape is "None" in Python; here rows arrive already
//! typed as three strings. Left to the Python (`None`): a number `int(text, 0)` would reject (a decimal with leading
//! zeros, a non-ASCII digit) or one wider than 128 bits.
use super::{cs, rx};

pub fn scalar_destination(ins: &[char]) -> Option<Vec<char>> {
    let re = rx(&[&cs(r"(?:move|addiu|addu|subu|lui|ori|andi|sll|sra|srl|lw|lh|lhu|lb|lbu|sltu?|sltiu?)\s+(\$(?:s[0-7]|fp)),")], 0);
    re.match_at(ins, 0).map(|m| ins[m[2].unwrap()..m[3].unwrap()].to_vec())
}

fn fullmatch(pat: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    let re = rx(&[&cs("(?:"), &cs(pat), &cs(r")\Z")], 0);
    re.match_at(t, 0)
}

/// `int(text, 0)` for text of the shape `-?(0x[0-9a-f]+|\d+)`: `Err(())` = Python raises or the value is too wide.
fn int0(t: &[char]) -> Result<i128, ()> {
    let (neg, rest) = match t.first() {
        Some('-') => (true, &t[1..]),
        _ => (false, t),
    };
    let (radix, digits): (u32, &[char]) = if rest.len() >= 2 && rest[0] == '0' && rest[1] == 'x' { (16, &rest[2..]) } else { (10, rest) };
    if digits.is_empty() || !digits.iter().all(|c| c.is_digit(radix)) {
        return Err(());
    }
    if radix == 10 && digits.len() > 1 && digits[0] == '0' && digits.iter().any(|&c| c != '0') {
        return Err(());
    }
    let mut v: i128 = 0;
    for c in digits {
        v = v.checked_mul(radix as i128).and_then(|x| x.checked_add(c.to_digit(radix).unwrap() as i128)).ok_or(())?;
    }
    Ok(if neg { -v } else { v })
}

pub enum Residual {
    Spill { old: i128, new: i128, register: Vec<char>, frame: i128 },
    Register { target: Vec<char>, candidate: Vec<char> },
}

/// `Some(None)`: Python returns None. Outer `None`: left to the Python (see the module comment).
pub fn read(rows: &[[Vec<char>; 3]]) -> Option<Option<Residual>> {
    if rows.is_empty() {
        return Some(None);
    }
    let differences: Vec<&[Vec<char>; 3]> = rows.iter().filter(|r| r[0] != [' ']).collect();
    if !(1..=6).contains(&differences.len()) {
        return Some(None);
    }
    if differences.iter().all(|r| r[0] == ['s']) {
        let mut frames = vec![];
        for side in [1usize, 2] {
            let mut values = vec![];
            for r in rows {
                if let Some(m) = fullmatch(r"addiu \$sp, \$sp, (-0x[0-9a-f]+|-\d+)", &r[side]) {
                    values.push(int0(&r[side][m[2].unwrap()..m[3].unwrap()]).ok()?);
                }
            }
            if values.len() != 1 {
                return Some(None);
            }
            frames.push(-values[0]);
        }
        if frames[0] != frames[1] {
            return Some(None);
        }
        let frame = frames[0];
        let mut slots: Vec<(i128, i128, Vec<char>)> = vec![];
        let mut ops: Vec<Vec<char>> = vec![];
        let pattern = r"(lw|sw) \$(\w+), (0x[0-9a-f]+|\d+)\(\$sp\)";
        for r in differences {
            let (a, b) = (&r[1], &r[2]);
            let (x, y) = (fullmatch(pattern, a), fullmatch(pattern, b));
            let (x, y) = match (x, y) {
                (Some(x), Some(y)) => (x, y),
                _ => return Some(None),
            };
            let g = |t: &Vec<char>, m: &Vec<Option<usize>>, k: usize| t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec();
            if (g(a, &x, 1), g(a, &x, 2)) != (g(b, &y, 1), g(b, &y, 2)) {
                return Some(None);
            }
            let reg = g(a, &x, 2);
            if ["sp", "ra", "gp", "zero"].iter().any(|n| reg == cs(n)) {
                return Some(None);
            }
            let old = int0(&g(b, &y, 3)).ok()?;
            let new = int0(&g(a, &x, 3)).ok()?;
            if old == new || [old, new].iter().any(|v| v % 4 != 0 || !(16 <= *v && *v < frame)) {
                return Some(None);
            }
            let slot = (old, new, reg);
            if !slots.contains(&slot) {
                slots.push(slot);
            }
            ops.push(g(a, &x, 1));
        }
        ops.sort();
        if slots.len() != 1 || ops != [cs("lw"), cs("sw")] {
            return Some(None);
        }
        let (old, new, register) = slots.pop().unwrap();
        return Some(Some(Residual::Spill { old, new, register, frame }));
    }
    if differences.iter().all(|r| r[0] == ['r']) {
        let reg = rx(&[&cs(r"\$\w+")], 0);
        let mut pairs: Vec<(Vec<char>, Vec<char>)> = vec![];
        let blank = |t: &Vec<char>, spans: &Vec<Vec<Option<usize>>>| {
            let mut out = vec![];
            let mut at = 0;
            for m in spans {
                out.extend_from_slice(&t[at..m[0].unwrap()]);
                out.extend(cs("REG"));
                at = m[1].unwrap();
            }
            out.extend_from_slice(&t[at..]);
            out
        };
        for r in differences {
            let (a, b) = (&r[1], &r[2]);
            let (left, right) = (reg.find_all(a), reg.find_all(b));
            if left.len() != right.len() || blank(a, &left) != blank(b, &right) {
                return Some(None);
            }
            for (l, r2) in left.iter().zip(&right) {
                let (x, y) = (a[l[0].unwrap()..l[1].unwrap()].to_vec(), b[r2[0].unwrap()..r2[1].unwrap()].to_vec());
                if x != y && !pairs.contains(&(x.clone(), y.clone())) {
                    pairs.push((x, y));
                }
            }
        }
        if pairs.len() != 1 {
            return Some(None);
        }
        let (target, candidate) = pairs.pop().unwrap();
        for r in [&target, &candidate] {
            if fullmatch(r"\$(?:v[01]|t[0-9]|s[0-7])", r).is_none() {
                return Some(None);
            }
        }
        return Some(Some(Residual::Register { target, candidate }));
    }
    Some(None)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_local_storage.scalar_destination" => Some(opt(scalar_destination(&text(a[0])), |v| s(&v))),
        "mips_local_storage.read" => {
            let mut rows = vec![];
            for r in items(a[0]) {
                let parts = if r.starts_with('[') { items(r) } else { return Some(opt::<()>(None, |_| String::new())) };
                if parts.len() != 3 {
                    return Some("none".into());
                }
                rows.push([text(parts[0]), text(parts[1]), text(parts[2])]);
            }
            Some(match read(&rows) {
                None => "ni".into(),
                Some(None) => "none".into(),
                Some(Some(Residual::Spill { old, new, register, frame })) => {
                    wire_record(&[("kind", s(&cs("spill"))), ("old", old.to_string()), ("new", new.to_string()), ("register", s(&register)), ("frame", frame.to_string())])
                }
                Some(Some(Residual::Register { target, candidate })) => wire_record(&[("kind", s(&cs("register"))), ("target", s(&target)), ("candidate", s(&candidate))]),
            })
        }
        _ => None,
    }
}
