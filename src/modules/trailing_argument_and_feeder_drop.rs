//! Rust-only repair: a call's last argument dropped with its prototype's parameter, and the local that only fed it.
//!
//! m2c passes a register the callee's own definition never takes. An N64 save screen on KMC GCC 2.7.2.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "trailing_argument_and_feeder_drop",
    families: &["trailing_argument_and_feeder_drop"],
    needs: &["source", "name", "asm"],
    order: 231,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "trailing_argument_and_feeder_drop";

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let head = &part.clean[..part.opening];
    let mut out: Vec<(Text, Text)> = vec![];
    for proto in re_m(r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+\**)+([A-Za-z_]\w*)\s*\(([^()\n]*),[^(),\n]*\)\s*;").find_all(head) {
        let callee: String = head[proto[2].unwrap()..proto[3].unwrap()].iter().collect();
        let body = &part.clean[part.opening..end];
        let calls = re(&format!(r"(?<![\w.>]){callee}\s*\([^;\n]*, ([A-Za-z_]\w*)\);")).find_all(body);
        let [call] = &calls[..] else { continue };
        let fed: String = body[call[2].unwrap()..call[3].unwrap()].iter().collect();
        // the listing sets no register for it: a stacked argument, or no listing, shows nothing either way
        let position = head[proto[4].unwrap()..proto[5].unwrap()].iter().filter(|&&c| c == ',').count() + 1;
        let listed = super::call_arity_from_registers::calls(asm);
        let mut sites = listed.iter().filter(|c| c.0 == callee).peekable();
        if position > 3 || sites.peek().is_none() || sites.any(|c| c.1[position].is_some()) {
            continue;
        }
        let mut child = source.to_vec();
        child.splice(part.opening + call[2].unwrap() - 2..part.opening + call[3].unwrap(), std::iter::empty());
        // the prototype's last parameter
        child.splice(proto[5].unwrap()..proto[1].unwrap(), ");".chars());
        // locals that now only get written, one feeding the next
        let mut gone = vec![fed];
        while let Some(local) = gone.pop() {
            let Some(now) = view(&child, name) else { break };
            let stop = now.end.min(now.clean.len());
            let inner = now.clean[now.opening..stop].to_vec();
            let writes = re_m(&format!(r"^[ \t]*{local} = ([^;\n]*);[ \t]*\n")).find_all(&inner);
            let declaration = re_m(&format!(r"^[ \t]*[A-Za-z_]\w*(?: \*)?\s*\*?{local};[ \t]*\n")).search(&inner, 0);
            let mentions = re(&format!(r"(?<![\w.>]){local}\b")).find_all(&inner).len();
            let Some(declaration) = declaration else { continue };
            // a write that calls or steps something does more than feed the local
            let works = re(r"\w\s*\(|\+\+|--");
            if mentions != writes.len() + 1 || writes.iter().any(|w| works.search(&inner[w[2].unwrap()..w[3].unwrap()], 0).is_some()) {
                continue;
            }
            let mut edits: Vec<(usize, usize)> = writes.iter().map(|w| (w[0].unwrap(), w[1].unwrap())).collect();
            for w in &writes {
                let value: Text = inner[w[2].unwrap()..w[3].unwrap()].to_vec();
                gone.extend(re(r"(?<![\w.>])([A-Za-z_]\w*)\b").find_all(&value).iter().map(|v| value[v[2].unwrap()..v[3].unwrap()].iter().collect::<String>()));
            }
            edits.push((declaration[0].unwrap(), declaration[1].unwrap()));
            edits.sort_by_key(|e| std::cmp::Reverse(e.0));
            for (a, b) in edits {
                child.drain(now.opening + a..now.opening + b);
            }
        }
        out.push((cs(FAMILY), child));
    }
    out.truncate(8);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "trailing_argument_and_feeder_drop.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] }), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_argument_and_its_feeders_go() {
        let out = variants(&cs("s16 g(s32, u16 *);\nvoid f(void) {\n    u16 *q;\n    u16 *t;\n\n    t = x;\n    q = t;\n    y = g(i, q);\n}\n"), &cs("f"), &cs("jal g\nnop\n"));
        assert_eq!(out[0].1.iter().collect::<String>(), "s16 g(s32);\nvoid f(void) {\n\n    y = g(i);\n}\n");
    }
}
