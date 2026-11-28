//! symbols.py: names for addresses in a ROM project (`SymbolTable`, `Symbol`, and the module's three patterns).
//! Every method is ported; addresses and sizes are `i128` (Python ints; one beyond 128 bits is out of domain).
//! The stateful class is exercised by `tests/module_diff_stateful.py` (`symbols.run`: a script of operations on
//! several tables), because tests/module_diff.py only drives plain functions.
use super::{cs, rx};
use crate::pyre::Regex;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Symbol {
    pub name: String,
    pub address: i128,
    pub size: i128,
    pub kind: String,
}

pub fn auto_name_rx() -> Regex {
    rx(&[&cs(r"^(?:func|D|B|jtbl|L|RO|STR|FLT|DBL|bss|data|sub|gUnknown|unk|off|dword|word|byte|loc)_([0-9A-Fa-f]{1,8})(?:_(?:overlay_[0-9]{3}|ovl_[0-9]{2,3}))?$")], 0)
}
pub fn ident_rx() -> Regex { rx(&[&cs(r"^[A-Za-z_]\w*$")], 0) }
pub fn asm_local_rx() -> Regex { rx(&[&cs(r"^\.L[A-Za-z0-9_.$]+$")], 0) }

/// `AUTO_NAME.match(name)` then `int(group(1), 16)`.
pub fn auto_address(rg: &Regex, name: &str) -> Option<i128> {
    let t = cs(name);
    let c = rg.match_at(&t, 0)?;
    let h: String = t[c[2].unwrap()..c[3].unwrap()].iter().collect();
    i128::from_str_radix(&h, 16).ok()
}

/// Python's `f"{value:08X}"`.
pub fn hex08(v: i128) -> String {
    if v < 0 { format!("-{:07X}", -v) } else { format!("{:08X}", v) }
}

#[derive(Default, Clone)]
pub struct SymbolTable {
    arena: Vec<Symbol>,
    pub by_name: HashMap<String, usize>,
    pub by_addr: HashMap<i128, usize>,
    pub starts: Vec<i128>,
}

impl SymbolTable {
    pub fn new(symbols: &[Symbol]) -> Self {
        let mut t = SymbolTable::default();
        for s in symbols { t.add(s.clone(), false, true); }
        t.reindex_symbols();
        t
    }
    pub fn reindex_symbols(&mut self) {
        let mut v: Vec<i128> = self.by_addr.keys().copied().collect();
        v.sort();
        self.starts = v;
    }
    pub fn add(&mut self, sym: Symbol, reindex: bool, alias: bool) {
        if let Some(&o) = self.by_addr.get(&sym.address) {
            if self.arena[o].name != sym.name && !alias {
                let old = self.arena[o].name.clone();
                self.by_name.remove(&old);
            }
        }
        let idx = self.arena.len();
        let (name, addr) = (sym.name.clone(), sym.address);
        self.arena.push(sym);
        self.by_name.insert(name, idx);
        self.by_addr.insert(addr, idx);
        if reindex { self.reindex_symbols(); }
    }
    pub fn alias(&mut self, sym: Symbol) {
        if !self.by_name.contains_key(&sym.name) {
            let idx = self.arena.len();
            let name = sym.name.clone();
            self.arena.push(sym);
            self.by_name.insert(name, idx);
        }
    }
    /// An independent table with the same names (aliases included).
    pub fn copy(&self) -> SymbolTable { self.clone() }
    /// `None`: Python raises `KeyError`.
    pub fn rename(&mut self, old: &str, new: &str) -> Option<Symbol> {
        let idx = self.by_name.remove(old)?;
        self.arena[idx].name = new.to_string();
        self.by_name.insert(new.to_string(), idx);
        Some(self.arena[idx].clone())
    }
    pub fn resolve(&self, rg: &Regex, name: &str) -> Option<i128> {
        match self.by_name.get(name) {
            Some(&i) => Some(self.arena[i].address),
            None => auto_address(rg, name),
        }
    }
    pub fn name_at(&self, address: i128) -> (String, i128) {
        if let Some(&i) = self.by_addr.get(&address) { return (self.arena[i].name.clone(), 0); }
        let n = self.starts.partition_point(|&s| s <= address);
        if n > 0 {
            let start = self.starts[n - 1];
            let sym = &self.arena[self.by_addr[&start]];
            if address < start + sym.size { return (sym.name.clone(), address - start); }
        }
        (format!("D_{}", hex08(address)), 0)
    }
    pub fn next_after(&self, address: i128) -> Option<i128> {
        let n = self.starts.partition_point(|&s| s <= address);
        self.starts.get(n).copied()
    }
    pub fn label(&self, address: i128) -> String {
        let (name, off) = self.name_at(address);
        if off != 0 { format!("{name}+0x{:X}", off) } else { name }
    }
    pub fn get_name(&self, name: &str) -> Option<&Symbol> { self.by_name.get(name).map(|&i| &self.arena[i]) }
    pub fn get_addr(&self, a: i128) -> Option<&Symbol> { self.by_addr.get(&a).map(|&i| &self.arena[i]) }
}

fn sym_str(y: &Symbol) -> String {
    use super::fmt::{s, tuple};
    tuple(&[s(&cs(&y.name)), y.address.to_string(), y.size.to_string(), s(&cs(&y.kind))])
}

fn sym_of(it: &[&str]) -> Symbol {
    use super::fmt::*;
    let st = |x: &str| text(x).iter().collect::<String>();
    Symbol { name: st(it[0]), address: it[1].parse().unwrap(), size: it[2].parse().unwrap(), kind: st(it[3]) }
}

/// The script: `a[0]` the initial symbols (`[name,address,size,kind]` each, text/ints in fmt spelling), `a[1]` the
/// operations (see tests/module_diff_stateful.py). Answers a list with one result per operation.
fn run(a: &[&str]) -> String {
    use super::fmt::*;
    let st = |x: &str| text(x).iter().collect::<String>();
    let init: Vec<Symbol> = items(a[0]).iter().map(|x| sym_of(&items(x))).collect();
    let mut tables: Vec<SymbolTable> = vec![SymbolTable::new(&init), SymbolTable::new(&init)];
    let (auto, ident, asm) = (auto_name_rx(), ident_rx(), asm_local_rx());
    let mut out: Vec<String> = vec![];
    for op in items(a[1]) {
        let o = items(op);
        let code: i32 = o[0].parse().unwrap();
        let t: usize = o.get(1).map_or(0, |x| x.parse().unwrap_or(0));
        let r = match code {
            0 => {
                tables[t].add(sym_of(&o[2..6]), o[6] == "1", o[7] == "1");
                "none".to_string()
            }
            1 => { tables[t].alias(sym_of(&o[2..6])); "none".to_string() }
            2 => match tables[t].rename(&st(o[2]), &st(o[3])) { Some(y) => sym_str(&y), None => "raise".into() },
            3 => opt(tables[t].resolve(&auto, &st(o[2])), |v| v.to_string()),
            4 => { let (n, off) = tables[t].name_at(o[2].parse().unwrap()); tuple(&[s(&cs(&n)), off.to_string()]) }
            5 => opt(tables[t].next_after(o[2].parse().unwrap()), |v| v.to_string()),
            6 => s(&cs(&tables[t].label(o[2].parse().unwrap()))),
            7 => { let dst: usize = o[2].parse().unwrap(); tables[dst] = tables[t].copy(); "none".to_string() }
            8 => { tables[t].reindex_symbols(); "none".to_string() }
            9 => opt(auto_address(&auto, &st(o[1])), |v| v.to_string()),
            10 => b(ident.match_at(&cs(&st(o[1])), 0).is_some()),
            11 => b(asm.match_at(&cs(&st(o[1])), 0).is_some()),
            12 => opt(tables[t].get_name(&st(o[2])), sym_str),
            13 => opt(tables[t].get_addr(o[2].parse().unwrap()), sym_str),
            14 => list(&tables[t].starts, |v| v.to_string()),
            _ => panic!("op"),
        };
        out.push(r);
    }
    format!("[{}]", out.join(","))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    match name {
        "symbols.run" => Some(run(a)),
        _ => None,
    }
}
