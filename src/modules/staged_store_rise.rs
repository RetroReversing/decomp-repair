//! staged_store_rise.py: a stored value read into a block local a few statements ahead of the store. Complete except where
//! the expression reader raises beyond ParseError or an integer outgrows 128 bits (`variants` then returns `None`).
use super::expression_terms::{bare, names, parse, pure, sites, Info, Node, Raise, Site, Types};
use super::pattern_repairs::{group, re};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

const FAMILY: &str = "staged_store_rise";
const LIMIT: usize = 32;
const LOCAL: &str = "__rise";

#[derive(Clone, Debug, PartialEq)]
enum Field {
    Member(String),
    Offset(u128),
}

type R<T> = Result<T, Raise>;
type Store = (Node, Node);

fn number(node: &Node) -> R<Option<u128>> {
    let node = bare(node);
    if node.kind != "num" {
        return Ok(None);
    }
    let t = node.op.trim_end_matches(['u', 'U', 'l', 'L']);
    let (digits, radix) = if t.starts_with("0x") || t.starts_with("0X") { (&t[2..], 16) } else { (t, 10) };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return Ok(None);
    }
    if radix == 10 && digits.len() > 1 && digits.starts_with('0') && digits.chars().any(|c| c != '0') {
        return Ok(None);
    }
    u128::from_str_radix(digits, radix).map(Some).map_err(|_| Raise)
}

fn through_casts(node: &Node) -> &Node {
    let mut n = bare(node);
    while n.kind == "cast" {
        n = bare(n.kids.last().unwrap());
    }
    n
}

fn field(node: &Node) -> R<Option<Field>> {
    let node = bare(node);
    if node.kind == "member" {
        return Ok(match &node.info {
            Some(Info::Name(n)) => Some(Field::Member(n.clone())),
            _ => return Err(Raise),
        });
    }
    if node.kind == "field" {
        let offset = number(&node.kids[1])?;
        let base = through_casts(&node.kids[0]);
        return Ok(match offset {
            Some(o) if base.kind == "id" => Some(Field::Offset(o)),
            _ => None,
        });
    }
    if node.kind != "unary" || node.op != "*" {
        return Ok(None);
    }
    let inner = through_casts(&node.kids[0]);
    if inner.kind == "id" {
        return Ok(Some(Field::Offset(0)));
    }
    if inner.kind == "binary" && inner.op == "+" {
        let offset = number(&inner.kids[1])?;
        let base = through_casts(&inner.kids[0]);
        if let Some(o) = offset {
            if base.kind == "id" {
                return Ok(Some(Field::Offset(o)));
            }
        }
    }
    Ok(None)
}

fn loads(node: &Node) -> R<Option<Vec<Field>>> {
    let node = bare(node);
    if let Some(f) = field(node)? {
        if node.kind == "member" {
            let mut base = through_casts(&node.kids[0]);
            if base.kind == "unary" && base.op == "&" {
                base = bare(&base.kids[0]);
            }
            if base.kind != "id" {
                return Ok(None);
            }
        }
        return Ok(Some(vec![f]));
    }
    if ["index", "member", "field"].contains(&node.kind.as_str()) || (node.kind == "unary" && node.op == "*") {
        return Ok(None);
    }
    let mut found = vec![];
    for kid in &node.kids {
        match loads(kid)? {
            None => return Ok(None),
            Some(mut v) => found.append(&mut v),
        }
    }
    Ok(Some(found))
}

fn store_of(types: &Types, source: &[char], records: &[String], site: &Site) -> R<Option<Store>> {
    if site.kind != "expr" || site.statement.is_none() || site.labeled {
        return Ok(None);
    }
    let mut set: BTreeSet<String> = types.typedefs.keys().cloned().collect();
    set.extend(records.iter().cloned());
    let Some(root) = parse(source, site.start, site.end, &set)? else { return Ok(None) };
    let root = bare(&root);
    if root.kind != "assign" || root.op != "=" {
        return Ok(None);
    }
    let (target, value) = (bare(&root.kids[0]), &root.kids[1]);
    if !pure(target) || !pure(value) {
        return Ok(None);
    }
    Ok(Some((target.clone(), value.clone())))
}

fn stageable(store: &Store) -> R<Option<(Field, Vec<Field>)>> {
    let (target, value) = store;
    let written = field(target)?;
    let mut inner = through_casts(value);
    if inner.kind == "binary" && (inner.op == "+" || inner.op == "-") && number(&inner.kids[1])?.is_some() {
        inner = bare(&inner.kids[0]);
    }
    let Some(written) = written else { return Ok(None) };
    if field(inner)?.is_none() {
        return Ok(None);
    }
    Ok(loads(value)?.map(|read| (written, read)))
}

fn crossable(store: &Option<Store>, read: &[Field], used: &BTreeSet<String>) -> R<bool> {
    let Some((target, _)) = store else { return Ok(false) };
    if target.kind == "id" {
        return Ok(!used.contains(&target.op));
    }
    let Some(f) = field(target)? else { return Ok(false) };
    Ok(read.iter().all(|r| match (&f, r) {
        (Field::Member(_), Field::Member(_)) | (Field::Offset(_), Field::Offset(_)) => &f != r,
        _ => false,
    }))
}

fn spelling(ty: &Option<super::expression_terms::Ty>) -> Option<String> {
    let ty = ty.as_ref()?;
    if (ty.kind != "int" && ty.kind != "ptr") || (ty.kind == "ptr" && ty.target.is_none()) {
        return None;
    }
    Some(if ty.kind == "ptr" { ty.spelling.clone() } else { format!("{} ", ty.spelling) })
}

struct Move {
    block: usize,
    statement: usize,
    store: Store,
    written: Field,
    distance: usize,
}

fn found(source: &[char], types: &Types, records: &[String]) -> R<Vec<Move>> {
    let mut blocks: Vec<(usize, Vec<Site>)> = vec![];
    for site in sites(source, types) {
        if site.kind != "init" {
            match blocks.iter_mut().find(|(b, _)| *b == site.block) {
                Some((_, v)) => v.push(site),
                None => blocks.push((site.block, vec![site])),
            }
        }
    }
    let mut out = vec![];
    for (block, members) in &blocks {
        let mut stores: Vec<Option<Store>> = vec![];
        for site in members {
            stores.push(store_of(types, source, records, site)?);
        }
        for at in 0..stores.len() {
            let Some(store) = &stores[at] else { continue };
            let Some((written, read)) = stageable(store)? else { continue };
            let used = names(&store.1);
            for distance in 1..=at {
                let before = &members[at - distance];
                let (a, b) = (before.end, members[at - distance + 1].start);
                let between = if a < b { &source[a..b] } else { &source[0..0] };
                if between.contains(&'{') || between.contains(&'}') || !crossable(&stores[at - distance], &read, &used)? {
                    break;
                }
                out.push(Move { block: *block, statement: before.statement.ok_or(Raise)?, store: store.clone(), written: written.clone(), distance });
            }
        }
    }
    Ok(out)
}

type Change = (usize, usize, String);

fn changes(source: &[char], types: &Types, mv: &Move) -> R<Vec<Change>> {
    let (target, value) = (&mv.store.0, &mv.store.1);
    let line = source[..mv.statement].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let indent: String = source[line..mv.statement].iter().collect();
    let gap = if indent.chars().all(py_isspace) { format!("\n{indent}") } else { " ".to_string() };
    let ty = spelling(&types.of(target)?).ok_or(Raise)?;
    let text: String = source[value.start..value.end].iter().collect();
    Ok(vec![
        (mv.block + 1, mv.block + 1, format!("{gap}{ty}{LOCAL};")),
        (mv.statement, mv.statement, format!("{LOCAL} = {text};{gap}")),
        (value.start, value.end, LOCAL.to_string()),
    ])
}

fn rank(mv: &Move) -> R<(bool, usize)> {
    Ok((field(&mv.store.1)?.is_some(), mv.distance))
}

fn apply(source: &[char], mut edits: Vec<Change>) -> String {
    edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    let mut s: Vec<char> = source.to_vec();
    for (start, end, text) in edits {
        let mut next: Vec<char> = s[..start].to_vec();
        next.extend(text.chars());
        next.extend_from_slice(&s[end.min(s.len())..]);
        s = next;
    }
    s.iter().collect()
}

/// `variants(source, name, header)`; `None` only where Python raises or an integer outgrows 128 bits.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, String)>> {
    run(source, name, header).ok()
}

fn run(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, String)>> {
    let flat: String = source.iter().collect();
    if flat.contains(LOCAL) || re(r"\b(?:volatile|asm|__asm__)\b").search(source, 0).is_some() {
        return Ok(vec![]);
    }
    let types = Types::new(source, name, header);
    if !types.ok {
        return Ok(vec![]);
    }
    let records: Vec<String> = if flat.contains("typedef") {
        let rx = re(r"\}\s*([A-Za-z_]\w*)\s*;");
        rx.find_all(source).iter().map(|m| group(source, m, 1).iter().collect()).collect()
    } else {
        vec![]
    };
    let mut moves = vec![];
    for mv in found(source, &types, &records)? {
        if spelling(&types.of(&mv.store.0)?).is_some() {
            moves.push(mv);
        }
    }
    // the same member staged over the same distance in several blocks: all of them at once, one per block
    let mut groups: Vec<((Field, usize), Vec<usize>)> = vec![];
    for (i, mv) in moves.iter().enumerate() {
        let key = (mv.written.clone(), mv.distance);
        let g = match groups.iter_mut().position(|(k, _)| *k == key) {
            Some(p) => &mut groups[p].1,
            None => {
                groups.push((key, vec![]));
                &mut groups.last_mut().unwrap().1
            }
        };
        if !g.iter().any(|&j| moves[j].block == mv.block) {
            g.push(i);
        }
    }
    let mut multi: Vec<((bool, usize), &Vec<usize>)> = vec![];
    for (_, g) in &groups {
        if g.len() > 1 {
            multi.push((rank(&moves[g[0]])?, g));
        }
    }
    multi.sort_by_key(|(k, _)| *k);
    let mut out: Vec<String> = vec![];
    for (_, g) in multi {
        let mut edits = vec![];
        for &i in g {
            edits.extend(changes(source, &types, &moves[i])?);
        }
        out.push(apply(source, edits));
    }
    let mut ranked = vec![];
    for mv in &moves {
        ranked.push((rank(mv)?, mv));
    }
    ranked.sort_by_key(|(k, _)| *k);
    for (_, mv) in ranked {
        out.push(apply(source, changes(source, &types, mv)?));
    }
    let mut unique: Vec<String> = vec![];
    for t in out {
        if !unique.contains(&t) {
            unique.push(t);
        }
    }
    unique.truncate(LIMIT);
    Ok(unique.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "staged_store_rise.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            let r = variants(&text(a[0]), &text(a[1]), &header)?;
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(&t.chars().collect::<Vec<_>>())])))
        }
        _ => None,
    }
}
