//! mips_callback_flow.py: conservative scalar MIPS callback dataflow, bounded to each declared function (`trace`).
//! `trace` answers `None` (keep the Python) only for a function whose `rom` is negative or a negative `max_calls`
//! (Python slices from the end there). Values are the Python tuples: `Expr(n, terms)` is `('expr', n, terms)` and
//! `Load` is `('load', address, None, 'load:PC', chain)`.
use std::collections::{BTreeMap, VecDeque};

type Terms = Vec<(String, i64)>;
type Expr = (i64, Terms);
type Chain = Vec<(i64, String)>;

#[derive(Clone, PartialEq, Debug)]
enum V {
    Expr(i64, Terms),
    Load(Box<(Expr, String, Chain)>), // address, v[3], chain
}

type State = (BTreeMap<u32, V>, BTreeMap<i64, V>);

fn expr(n: i64, terms: impl IntoIterator<Item = (String, i64)>) -> Expr {
    let mut t: Terms = terms.into_iter().collect();
    t.sort();
    (n & 0xffffffff, t)
}

fn scalar(v: &V) -> Expr {
    match v {
        V::Load(l) => expr(0, [(l.1.clone(), 1)]),
        V::Expr(n, t) => (*n, t.clone()),
    }
}

fn add(a: &V, b: &V, sign: i64) -> Option<Expr> {
    let (a, b) = (scalar(a), scalar(b));
    let mut terms: Vec<(String, i64)> = a.1.clone();
    for (k, v) in &b.1 {
        match terms.iter_mut().find(|t| t.0 == *k) {
            Some(t) => t.1 += sign * v,
            None => terms.push((k.clone(), sign * v)),
        }
    }
    terms.retain(|t| t.1 != 0);
    if terms.len() > 2 || terms.iter().any(|t| t.1.abs() > 256) { return None; }
    Some(expr(a.0 + sign * b.0, terms))
}

fn merge_map<K: Ord + Copy>(x: &BTreeMap<K, V>, y: &BTreeMap<K, V>) -> BTreeMap<K, V> {
    x.iter().filter(|(k, v)| y.get(*k) == Some(*v)).map(|(k, v)| (*k, v.clone())).collect()
}

fn merge(a: &State, b: &State) -> State {
    (merge_map(&a.0, &b.0), merge_map(&a.1, &b.1))
}

fn with_chain(v: V, pc: i64, label: &str) -> V {
    match v {
        V::Load(l) => { let (a, k, mut c) = *l; c.push((pc, label.to_string())); V::Load(Box::new((a, k, c))) }
        o => o,
    }
}

fn word(image: &[u8], at: usize, little: bool) -> u64 {
    let e = (at + 4).min(image.len());
    let s = if at < e { &image[at..e] } else { &[][..] };
    let mut w = 0u64;
    if little { for b in s.iter().rev() { w = (w << 8) | *b as u64; } } else { for b in s { w = (w << 8) | *b as u64; } }
    w
}

pub struct Func { pub name: String, pub rom: i64, pub size: i64, pub vram: i64, pub handwritten: bool }

pub struct Rec { name: String, pc: i64, la: Expr, chain: Chain }

fn instruction(image: &[u8], little: bool, at: usize, state: &State, base: i64, start: i64) -> State {
    let (mut regs, mut stack) = (state.0.clone(), state.1.clone());
    let w = word(image, at, little);
    let (op, rs, rt, rd, f) = ((w >> 26) as u32, ((w >> 21) & 31) as u32, ((w >> 16) & 31) as u32, ((w >> 11) & 31) as u32, (w & 63) as u32);
    let pc = base + at as i64 - start;
    let imm: i64 = (w & 65535) as i64 - if w & 32768 != 0 { 65536 } else { 0 };
    let val = |regs: &BTreeMap<u32, V>, r: u32| -> V {
        if r == 0 { V::Expr(0, vec![]) } else { regs.get(&r).cloned().unwrap_or_else(|| { let e = expr(0, [(format!("unknown:{pc}:{r}"), 1)]); V::Expr(e.0, e.1) }) }
    };
    let ev = |e: Expr| V::Expr(e.0, e.1);
    let mut out: Option<V> = None;
    let mut dest = 0u32;
    if op == 15 {
        out = Some(ev(expr(((w & 65535) << 16) as i64, []))); dest = rt;
    } else if op == 9 {
        out = add(&val(&regs, rs), &ev(expr(imm, [])), 1).map(ev); dest = rt;
    } else if op == 13 {
        let a = val(&regs, rs);
        out = match &a { V::Expr(n, t) if t.is_empty() => Some(ev(expr(*n | (w & 65535) as i64, []))), _ => None };
        dest = rt;
    } else if op == 0 && (f == 33 || f == 35 || f == 37) {
        dest = rd;
        if rt == 0 { out = Some(val(&regs, rs)); }
        else if rs == 0 && f != 35 { out = Some(val(&regs, rt)); }
        else if f != 37 { out = add(&val(&regs, rs), &val(&regs, rt), if f == 33 { 1 } else { -1 }).map(ev); }
    } else if op == 0 && f == 0 {
        let a = scalar(&val(&regs, rt));
        let n = ((w >> 6) & 31) as u32;
        dest = rd;
        if a.1.iter().all(|(_, v)| ((*v as i128) << n).abs() <= 256) {
            out = Some(ev(expr(((a.0 as i128) << n) as i64, a.1.iter().map(|(k, v)| (k.clone(), v << n)))));
        }
    } else if op == 35 || op == 43 {
        let address = add(&val(&regs, rs), &ev(expr(imm, [])), 1);
        let private = matches!(&address, Some(a) if a.1 == vec![("stack".to_string(), 1)]);
        if op == 43 {
            if private {
                let v = with_chain(val(&regs, rt), pc, "stack spill");
                stack.insert(address.unwrap().0, v);
            } else { stack.clear(); }
        } else {
            dest = rt;
            if private {
                out = stack.get(&address.unwrap().0).cloned().map(|v| with_chain(v, pc, "stack restore"));
            } else if let Some(a) = address {
                let parent = val(&regs, rs);
                let chain: Chain = match &parent { V::Load(l) => l.2.clone(), _ => vec![] };
                let mut c = chain;
                c.push((pc, format!("load field {imm:+}")));
                out = Some(V::Load(Box::new((a, format!("load:{pc}"), c))));
            }
        }
    } else if w == 0 {
    } else {
        regs.clear();
        stack.clear();
    }
    if dest != 0 {
        match out {
            None => { regs.remove(&dest); }
            Some(o) => {
                let o = if matches!(o, V::Load(_)) && op != 35 { with_chain(o, pc, "register copy") } else { o };
                regs.insert(dest, o);
            }
        }
    }
    (regs, stack)
}

pub fn trace(image: &[u8], functions: &[Func], little: bool, max_words: i64, max_calls: i64) -> Option<(Vec<Rec>, bool)> {
    let mut results: Vec<Rec> = vec![];
    let mut steps: i64 = 0;
    if max_calls < 0 { return None; }
    for func in functions {
        if func.handwritten { continue; }
        if func.rom < 0 { return None; }
        let start = func.rom;
        let end = (start + func.size).min(image.len() as i64);
        let base = func.vram;
        let mut incoming: BTreeMap<i64, State> = BTreeMap::new();
        let mut init = BTreeMap::new();
        let e = expr(0, [("stack".to_string(), 1)]);
        init.insert(29u32, V::Expr(e.0, e.1));
        incoming.insert(start, (init, BTreeMap::new()));
        let mut queue: VecDeque<i64> = VecDeque::from([start]);
        let mut records: Vec<(i64, Rec)> = vec![];
        let offer = |incoming: &mut BTreeMap<i64, State>, queue: &mut VecDeque<i64>, at: i64, state: State| {
            if !(start <= at && at < end) || at % 4 != 0 { return; }
            let new = match incoming.get(&at) { None => state, Some(old) => merge(old, &state) };
            if incoming.get(&at) != Some(&new) {
                incoming.insert(at, new);
                queue.push_back(at);
            }
        };
        while let Some(at) = queue.pop_front() {
            steps += 1;
            if steps > max_words { return Some((results, true)); }
            let state = incoming[&at].clone();
            let w = word(image, at as usize, little);
            let (op, rs, rd, f) = ((w >> 26) as u32, ((w >> 21) & 31) as u32, ((w >> 11) & 31) as u32, (w & 63) as u32);
            let conditional = [1, 4, 5, 6, 7, 20, 21, 22, 23].contains(&op) || (op == 17 && rs == 8);
            let transfer = conditional || op == 2 || op == 3 || (op == 0 && (f == 8 || f == 9));
            if !transfer {
                let n = instruction(image, little, at as usize, &state, base, start);
                offer(&mut incoming, &mut queue, at + 4, n);
                continue;
            }
            let pc = base + at - start;
            records.retain(|r| r.0 != at);
            if op == 0 && f == 9 && rd != 0 {
                if let Some(V::Load(l)) = state.0.get(&rs) {
                    let mut chain = l.2.clone();
                    chain.push((pc, "indirect call".to_string()));
                    records.push((at, Rec { name: func.name.clone(), pc, la: l.0.clone(), chain }));
                }
            }
            if at + 8 > end { continue; }
            let slot = word(image, (at + 4) as usize, little);
            let slotop = (slot >> 26) as u32;
            if [1, 2, 3, 4, 5, 6, 7, 20, 21, 22, 23].contains(&slotop) || (slotop == 0 && (slot & 63 == 8 || slot & 63 == 9)) || (slotop == 17 && (slot >> 21) & 31 == 8) { continue; }
            let after = instruction(image, little, (at + 4) as usize, &state, base, start);
            if conditional {
                let imm: i64 = (w & 65535) as i64 - if w & 32768 != 0 { 65536 } else { 0 };
                if op == 1 && (w >> 16) & 31 >= 16 { continue; }
                offer(&mut incoming, &mut queue, at + 4 + imm * 4, after.clone());
                let st = if [20, 21, 22, 23].contains(&op) || ((op == 1 || op == 17) && w & 0x20000 != 0) { state.clone() } else { after };
                offer(&mut incoming, &mut queue, at + 8, st);
            } else if op == 2 {
                let target = ((pc + 4) & 0xf0000000) | (((w & 0x3ffffff) << 2) as i64);
                offer(&mut incoming, &mut queue, start + target - base, after);
            } else if op == 3 || (op == 0 && f == 9) {
                let mut regs = BTreeMap::new();
                if let Some(sp) = after.0.get(&29) { regs.insert(29u32, sp.clone()); }
                offer(&mut incoming, &mut queue, at + 8, (regs, BTreeMap::new()));
            }
        }
        results.extend(records.into_iter().map(|r| r.1));
        if results.len() as i64 >= max_calls {
            results.truncate(max_calls as usize);
            return Some((results, true));
        }
    }
    Some((results, false))
}

/// One declared function: the positional form `[name, rom, size, vram, handwritten]`, or the record the Python callers pass
/// (`{'name', 'rom', 'size', 'vram'[, 'handwritten']}`), which the wire carries as a list of `[key, value]` pairs. A missing
/// `handwritten` (or `none`) is false, as `fn.get('handwritten')` is.
fn function_of(x: &str) -> Func {
    use super::fmt::*;
    let f = items(x);
    if f.first().map_or(false, |p| p.starts_with('[')) {
        let (mut name, mut rom, mut size, mut vram, mut handwritten) = (String::new(), 0i64, 0i64, 0i64, false);
        for pair in &f {
            let kv = items(pair);
            if kv.len() != 2 { continue; }
            let key: String = text(kv[0]).iter().collect();
            match key.as_str() {
                "name" => name = text(kv[1]).iter().collect(),
                "rom" => rom = int(kv[1]) as i64,
                "size" => size = int(kv[1]) as i64,
                "vram" => vram = int(kv[1]) as i64,
                "handwritten" => handwritten = !matches!(kv[1], "0" | "none" | "b:0" | "i:0"),
                _ => {}
            }
        }
        return Func { name, rom, size, vram, handwritten };
    }
    Func { name: text(f[0]).iter().collect(), rom: int(f[1]) as i64, size: int(f[2]) as i64, vram: int(f[3]) as i64, handwritten: f[4] != "0" }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_callback_flow.trace" => {
            let image: Vec<u8> = items(a[0]).iter().map(|x| x.parse::<u8>().unwrap()).collect();
            let functions: Vec<Func> = items(a[1]).iter().map(|x| function_of(x)).collect();
            let order: String = text(a[2]).iter().collect();
            Some(match trace(&image, &functions, order == "little", int(a[3]) as i64, int(a[4]) as i64) {
                None => "ni".into(),
                Some((recs, flag)) => {
                    let kv = |k: &str, v: String| format!("{}={}", s(&k.chars().collect::<Vec<_>>()), v);
                    let rec = |r: &Rec| format!("{{{},{},{},{}}}",
                        kv("function", s(&r.name.chars().collect::<Vec<_>>())),
                        kv("address", r.pc.to_string()),
                        kv("load_address", format!("({},{{{}}})", r.la.0, r.la.1.iter().map(|(k, v)| format!("{}={}", s(&k.chars().collect::<Vec<_>>()), v)).collect::<Vec<_>>().join(","))),
                        kv("evidence_chain", list(&r.chain, |(p, l)| format!("{{{},{}}}", kv("address", p.to_string()), kv("operation", s(&l.chars().collect::<Vec<_>>()))))));
                    tuple(&[list(&recs, rec), b(flag)])
                }
            })
        }
        _ => None,
    }
}
