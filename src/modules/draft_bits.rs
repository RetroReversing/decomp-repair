//! One-bit fields read off m2c's shifts and masks: `(s32) (p->unk28 << 0x1C) < 0` is `p->unk28_3`, and
//! `p->unk28 = 8 | p->unk28` is `p->unk28_3 = 1`. For `typed_draft`.
use super::c_tree::*;
use super::draft_tree::*;
use super::loop_types::*;
use std::collections::{BTreeMap, BTreeSet};

/// A member and bits of it: `(record, member)`, lowest bit, how many.
type Field = ((String, String), i64, i64);

fn member(e: &E, cx: &Cx) -> Option<(String, String, i64)> {
    let E::Mem(a, m, arrow) = e else { return None };
    let mut t = cx.ty(a)?;
    if *arrow {
        t = t.inner()?;
    }
    let r = cx.unit.record(&t)?;
    let m = r.members.iter().find(|x| x.name == *m)?;
    let t2 = cx.unit.plain(&m.ty);
    (t2.ptr == 0 && t2.dims.is_empty() && matches!(t2.base.as_str(), "u8" | "s8")).then(|| (t.base.clone(), m.name.clone(), 8))
}
fn plain(mut e: &E) -> &E {
    while let E::Cast(t, a) = e {
        if t.ptr > 0 || t.is_float() {
            break;
        }
        e = a;
    }
    e
}
/// The bits of a mask when they stand together.
fn run(mask: i64) -> Option<(i64, i64)> {
    let mask = mask & 0xFF;
    if mask == 0 {
        return None;
    }
    let low = mask.trailing_zeros() as i64;
    let n = mask.count_ones() as i64;
    (mask >> low == (1 << n) - 1).then_some((low, n))
}

/// What `e` does to a bit, as the field and the expression to put in its place.
fn bit(e: &E, cx: &Cx) -> Option<(Field, E, char)> {
    let shifted = |e: &E| -> Option<(E, (String, String), i64)> {
        let E::Bin("<<", m, k) = plain(e) else { return None };
        let m = plain(m);
        let (r, n, bits) = member(m, cx)?;
        let E::Num(k, _) = &**k else { return None };
        let at = 31 - k;
        (0..bits).contains(&at).then(|| (m.clone(), (r, n), at))
    };
    let field = |m: &E, at: i64, n: i64| {
        let E::Mem(a, name, arrow) = m else { unreachable!() };
        E::Mem(a.clone(), field_name(name, at, n), *arrow)
    };
    match e {
        E::Bin(op @ ("<" | ">="), a, z) if **z == num(0) => {
            let (m, key, at) = shifted(a)?;
            let f = field(&m, at, 1);
            Some(((key, at, 1), if *op == "<" { f } else { un("!", f) }, 's'))
        }
        E::Bin(">>", a, k) if matches!(**k, E::Num(31, _)) => {
            let (m, key, at) = shifted(a)?;
            Some(((key, at, 1), field(&m, at, 1), 'v'))
        }
        E::Asg(op, a, v) => {
            let (r, n, _) = member(a, cx)?;
            let (set, mask) = match *op {
                "|=" | "&=" => match &**v {
                    E::Num(c, _) => (*op == "|=", *c),
                    _ => return None,
                },
                "=" => match plain(v) {
                    E::Bin(o @ ("|" | "&"), x, y) => {
                        let (c, m) = match (plain(x), plain(y)) {
                            (E::Num(c, _), m) | (m, E::Num(c, _)) => (*c, m),
                            _ => return None,
                        };
                        if m != &**a {
                            return None;
                        }
                        (*o == "|", c)
                    }
                    _ => return None,
                },
                _ => return None,
            };
            // a field is cleared with `movs r0, #9; rsbs r0, r0, #0`; 0xF7 is a mask somebody wrote
            if !set && mask >= 0 {
                return None;
            }
            let (at, n2) = run(if set { mask } else { !mask })?;
            let ones = if set { (1 << n2) - 1 } else { 0 };
            Some((((r, n), at, n2), E::Asg("=", Box::new(field(a, at, n2)), Box::new(num(ones))), 'w'))
        }
        _ => None,
    }
}

fn field_name(m: &str, at: i64, n: i64) -> String {
    if n == 1 { format!("{m}_{at}") } else { format!("{m}_{at}_{n}") }
}

/// The source with every byte that is only read and written by bits split into fields of type `base`. `signed`: a bit tested by
/// its sign is a signed field, tested `< 0`. `big`: the first field stands at the top of its byte, as MIPS compilers place it.
pub fn bit_fields(source: &[char], header: &[char], name: &str, base: &str, signed: bool, big: bool) -> Option<Vec<char>> {
    let mut d = load_plain(source, header, name)?;
    let cx = &d.cx;
    let mut fields: BTreeMap<(String, String), BTreeSet<(i64, i64)>> = BTreeMap::new();
    let mut tested: BTreeSet<Field> = BTreeSet::new();
    let mut other: BTreeSet<(String, String)> = BTreeSet::new();
    fn see(e: &E, cx: &Cx, fields: &mut BTreeMap<(String, String), BTreeSet<(i64, i64)>>, tested: &mut BTreeSet<Field>, other: &mut BTreeSet<(String, String)>) {
        if let Some((f, by, how)) = bit(e, cx) {
            fields.entry(f.0.clone()).or_default().insert((f.1, f.2));
            if how == 's' {
                tested.insert(f);
            }
            // what the member is read through can hold another
            if let E::Asg(_, a, _) | E::Un("!", a) = &by {
                if let E::Mem(b, ..) = &**a {
                    see(b, cx, fields, tested, other);
                }
            } else if let E::Mem(b, ..) = &by {
                see(b, cx, fields, tested, other);
            }
            return;
        }
        if let Some((r, m, _)) = member(e, cx) {
            other.insert((r, m));
        }
        kids(e).into_iter().for_each(|k| see(k, cx, fields, tested, other));
    }
    each(&d.body, &mut |s| own(s).into_iter().for_each(|e| see(e, cx, &mut fields, &mut tested, &mut other)));
    // a field can't be read as a whole byte, nor have two shapes
    fields.retain(|k, f| {
        let mut end = 0;
        !other.contains(k) && f.iter().all(|(at, n)| {
            let y = *at >= end;
            end = at + n;
            y
        })
    });
    if fields.is_empty() {
        return None;
    }
    fn put(e: E, cx: &Cx, fields: &BTreeMap<(String, String), BTreeSet<(i64, i64)>>, signed: bool) -> E {
        if let Some((f, by, how)) = bit(&e, cx) {
            if fields.contains_key(&f.0) {
                let by = match by {
                    E::Un("!", m) if signed && how == 's' => bin(">=", *m, num(0)),
                    m if signed && how == 's' => bin("<", m, num(0)),
                    m => m,
                };
                return map_kids(by, &mut |k| put(k, cx, fields, signed));
            }
        }
        map_kids(e, &mut |k| put(k, cx, fields, signed))
    }
    let mut body = std::mem::take(&mut d.body);
    map_body(&mut body, &mut |e| put(e, cx, &fields, signed));
    d.body = body;
    let mut text = render(source, &d);
    for ((r, m), f) in &fields {
        let tested = |at: i64| signed && tested.contains(&((r.clone(), m.clone()), at, 1));
        text = split_member(&text, r, m, f, base, &tested, big)?;
    }
    Some(text)
}

/// The record's text with `u8 m;` as fields.
fn split_member(text: &[char], record: &str, m: &str, f: &BTreeSet<(i64, i64)>, base: &str, signed: &dyn Fn(i64) -> bool, big: bool) -> Option<Vec<char>> {
    let t: String = text.iter().collect();
    let tokens = lex(text)?;
    // `} Rec;` or `struct Rec {`
    let tag = record.split(' ').last()?;
    let word = |k: usize, w: &str| matches!(tokens.get(k), Some((T::Id(x), ..)) if x == w);
    let is = |k: usize, w: &str| matches!(tokens.get(k), Some((T::P(x), ..)) if *x == w);
    let mut open = vec![];
    let mut span = None;
    for k in 0..tokens.len() {
        if is(k, "{") {
            open.push(k);
        } else if is(k, "}") {
            let from = open.pop()?;
            if word(k + 1, tag) && is(k + 2, ";") || from > 0 && word(from - 1, tag) {
                span = Some((from, k));
                break;
            }
        }
    }
    let (from, to) = span?;
    let at = (from..to).find(|&k| word(k, m) && is(k + 1, ";") && matches!(&tokens[k - 1].0, T::Id(b) if b == "u8" || b == "s8"))?;
    let mut out: Vec<String> = vec![];
    let mut next = 0;
    for (low, n) in f {
        if *low > next {
            out.push(format!("{base} {m}_pad{next} : {};", low - next));
        }
        let ty = if signed(*low) { base.replacen('u', "s", 1) } else { base.to_string() };
        out.push(format!("{ty} {} : {n};", field_name(m, *low, *n)));
        next = low + n;
    }
    if next < 8 {
        out.push(format!("{base} {m}_pad{next} : {};", 8 - next));
    }
    if big {
        out.reverse();
    }
    let chars: Vec<char> = t.chars().collect();
    let (a, b) = (tokens[at - 1].1, tokens[at + 1].2);
    let mut new: Vec<char> = chars[..a].to_vec();
    new.extend(out.join("\n    ").chars());
    new.extend(&chars[b..]);
    Some(new)
}
