//! nested_assign_call_arms.py: a call after a tree of `if`s that set one of its arguments, made in each leaf of the
//! tree with the literal in place. Complete; `None` (`ni`) only where `arm_block_support::statements` hands back.
use super::arm_block_support::statements;
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, lstrip, re, rstrip, slice, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape, rx};
use crate::pyre::DOTALL;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "nested_assign_call_arms";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const MAX_LEAVES: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

#[derive(Clone, PartialEq, Eq)]
enum Node {
    Set(Text),
    If(Text, Vec<Node>, Vec<Node>),
}

#[derive(Clone, PartialEq, Eq)]
enum Tree {
    Call(Text),
    If(Text, Box<Tree>, Box<Tree>),
}

struct Parser<'a> {
    source: &'a [char],
    clean: &'a [char],
    assign: crate::pyre::Regex,
}

impl<'a> Parser<'a> {
    fn skip(&self, mut pos: usize) -> usize {
        while pos < self.clean.len() && py_isspace(self.clean[pos]) {
            pos += 1;
        }
        pos
    }

    fn block(&self, lo: usize, hi: usize) -> Option<Vec<Node>> {
        let (mut nodes, mut pos) = (vec![], self.skip(lo));
        let if_re = re(r"if\s*\(");
        while pos < hi {
            if let Some(hit) = self.assign.match_at(self.clean, pos) {
                nodes.push(Node::Set(self.clean[hit[2].unwrap()..hit[3].unwrap()].to_vec()));
                pos = self.skip(hit[1].unwrap());
                continue;
            }
            if if_re.match_at(slice(self.clean, pos, pos + 12), 0).is_none() {
                return None;
            }
            let (node, end) = self.branch(pos)?;
            nodes.push(node);
            pos = self.skip(end);
        }
        Some(nodes)
    }

    fn branch(&self, pos: usize) -> Option<(Node, usize)> {
        let clean = self.clean;
        let left = (pos..clean.len()).find(|i| clean[*i] == '(').unwrap_or(usize::MAX);
        if left == usize::MAX {
            return None; // `str.index` would raise; the caller checked `if\s*\(` first
        }
        let right = close_paren(clean, left).filter(|r| *r != 0)?;
        let cond = strip(slice(self.source, left + 1, right - 1)).to_vec();
        let at = self.skip(right);
        if slice(clean, at, at + 1) != ['{'] {
            return None;
        }
        let then_end = close(clean, at, '{', '}').filter(|e| *e != 0);
        let then = match then_end {
            Some(e) => self.block(at + 1, e - 1),
            None => None,
        }?;
        let then_end = then_end.unwrap();
        let (mut end, mut other) = (then_end, vec![]);
        let after = self.skip(then_end);
        if re(r"else\b").match_at(slice(clean, after, after + 5), 0).is_some() {
            let at = self.skip(after + 4);
            if slice(clean, at, at + 1) == ['{'] {
                let other_end = close(clean, at, '{', '}').filter(|e| *e != 0);
                other = match other_end {
                    Some(e) => self.block(at + 1, e - 1)?,
                    None => return None,
                };
                end = other_end.unwrap();
            } else if re(r"if\s*\(").match_at(slice(clean, at, at + 12), 0).is_some() {
                let (inner, e) = self.branch(at)?;
                other = vec![inner];
                end = e;
            } else {
                return None;
            }
        }
        Some((Node::If(cond, then, other), end))
    }
}

fn tree(sequence: &[Node], value: Option<&Text>) -> Option<Tree> {
    let mut value = value.cloned();
    for (index, node) in sequence.iter().enumerate() {
        match node {
            Node::Set(v) => value = Some(v.clone()),
            Node::If(cond, then, other) => {
                let rest = &sequence[index + 1..];
                let a: Vec<Node> = then.iter().chain(rest.iter()).cloned().collect();
                let b: Vec<Node> = other.iter().chain(rest.iter()).cloned().collect();
                let t = tree(&a, value.as_ref());
                let o = tree(&b, value.as_ref());
                return match (t, o) {
                    (Some(t), Some(o)) => Some(Tree::If(cond.clone(), Box::new(t), Box::new(o))),
                    _ => None,
                };
            }
        }
    }
    value.map(Tree::Call)
}

fn leaves(t: &Tree) -> usize {
    match t {
        Tree::Call(_) => 1,
        Tree::If(_, a, b) => leaves(a) + leaves(b),
    }
}

fn flip(t: &Tree) -> Tree {
    match t {
        Tree::Call(_) => t.clone(),
        Tree::If(cond, then, other) => {
            let (then, other) = (flip(then), flip(other));
            let neg = rx(&[&cs(r"!\s*\((.*)\)\Z")], DOTALL);
            if let Some(hit) = neg.match_at(cond, 0) {
                let open = cond.iter().position(|c| *c == '(').unwrap();
                if close_paren(cond, open) == Some(cond.len()) {
                    return Tree::If(strip(&cond[hit[2].unwrap()..hit[3].unwrap()]).to_vec(), Box::new(other), Box::new(then));
                }
            }
            Tree::If(cond.clone(), Box::new(then), Box::new(other))
        }
    }
}

fn render(t: &Tree, call: &dyn Fn(&[char]) -> Text, indent: &[char], step: &[char]) -> Text {
    let deeper: Text = indent.iter().chain(step.iter()).copied().collect();
    let line = |parts: &[&[char]]| -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() };
    match t {
        Tree::Call(v) => line(&[indent, &call(v), &cs("\n")]),
        Tree::If(cond, then, other) => {
            let mut text = line(&[indent, &cs("if ("), cond, &cs(")\n"), indent, &cs("{\n"), &render(then, call, &deeper, step), indent, &cs("}\n")]);
            match &**other {
                Tree::If(..) => {
                    text.extend(line(&[indent, &cs("else\n")]));
                    text.extend(render(other, call, indent, step));
                }
                Tree::Call(_) => {
                    text.extend(line(&[indent, &cs("else\n"), indent, &cs("{\n"), &render(other, call, &deeper, step), indent, &cs("}\n")]));
                }
            }
            text
        }
    }
}

fn contains(t: &[char], needle: &[char]) -> bool {
    needle.is_empty() || t.windows(needle.len()).any(|w| w == needle)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    variants_with(source, name, NUM, FAMILY, false)
}

/// The same tree of `if`s with another literal pattern and family name (`float_select_call_arms` passes float
/// literals). `loose_declarations`: a declaration line may declare other names too (`f32 s, t, r;`).
pub(crate) fn variants_with(
    source: &[char],
    name: &[char],
    num: &str,
    family: &str,
    loose_declarations: bool,
) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let clean = &clean[..];
    let opening = (span.0..span.1.min(clean.len())).find(|i| clean[*i] == '{');
    let end = opening.and_then(|o| close(clean, o, '{', '}')).filter(|e| *e != 0);
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    if slice(clean, opening, end).contains(&'#') {
        return Some(vec![]);
    }
    let mut out: Vec<(String, Text)> = vec![];
    let inner = slice(clean, opening + 1, end - 1);
    let mut opens = vec![opening];
    opens.extend(re(r"\{").find_all(inner).iter().map(|m| m[0].unwrap()));
    let if_re = re(r"if\s*\(");
    let call_re = re(&format!(r"({IDENT}\s*\()([^;{{}}]*)\)\s*;\Z"));
    let ident_re = re(&format!(r"(?<![\w.>&])({IDENT})(?!\s*\()"));
    let spacing = re(r"[ \t]*");
    let loose_decl = re(r"[ \t]*(?!return\b|goto\b|case\b|else\b|do\b)[A-Za-z_][\w \t]*[ \t*]+[\w \t,*]*;");
    for raw in opens {
        let block_open = if raw == opening { raw } else { opening + 1 + raw };
        let Some(block_close) = close(clean, block_open, '{', '}').filter(|e| *e != 0) else { continue };
        let spans = statements(clean, block_open as isize + 1, block_close as isize - 1)?;
        for pair in spans.windows(2) {
            let ((a, b), (c, d)) = (pair[0], pair[1]);
            if if_re.match_at(slice(clean, a, a + 12), 0).is_none() {
                continue;
            }
            let call_text = strip(slice(clean, c, d)).to_vec();
            let Some(call) = call_re.match_at(&call_text, 0) else { continue };
            let args = &call_text[call[4].unwrap()..call[5].unwrap()];
            let mut vars: Vec<Text> = vec![];
            for m in ident_re.find_all(args) {
                let v = args[m[2].unwrap()..m[3].unwrap()].to_vec();
                if !vars.contains(&v) {
                    vars.push(v);
                }
            }
            for var in vars {
                let vs = st(&escape(&var));
                let use_re = re(&format!(r"(?<![\w.>]){vs}\b"));
                let decl_re = re(&format!(r"[ \t]*[\w ]+[ \t]+\**[ \t]*{vs}[ \t]*;"));
                let mut outside = false;
                for m in use_re.find_all(inner) {
                    let at = opening + 1 + m[0].unwrap();
                    if a <= at && at < d {
                        continue;
                    }
                    let line_start = clean[..at].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
                    let declared = decl_re.match_at(&clean[line_start..], 0).is_some()
                        || (loose_declarations && loose_decl.match_at(&clean[line_start..], 0).is_some());
                    if !declared {
                        outside = true;
                        break;
                    }
                }
                if outside {
                    continue;
                }
                let assign = re(&format!(r"{vs}\s*=(?!=)\s*({num})\s*;"));
                let parser = Parser { source, clean, assign };
                let Some((node, node_end)) = parser.branch(a) else { continue };
                if node_end != b {
                    continue;
                }
                let Some(t) = tree(&[node], None) else { continue };
                if leaves(&t) > MAX_LEAVES || !contains(slice(clean, a, b), &var) {
                    continue;
                }
                let text_call = strip(slice(source, c, d)).to_vec();
                let sub_re = re(&format!(r"(?<![\w.>&]){vs}\b(?!\s*\()"));
                let make = |value: &[char]| -> Text {
                    let mut res = vec![];
                    let mut last = 0;
                    for m in sub_re.find_all(&text_call) {
                        res.extend(&text_call[last..m[0].unwrap()]);
                        res.extend(value);
                        last = m[1].unwrap();
                    }
                    res.extend(&text_call[last..]);
                    res
                };
                let line_start = source[..a].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
                let m = spacing.match_at(&source[line_start..a], 0).unwrap();
                let indent = source[line_start..line_start + m[1].unwrap()].to_vec();
                let step: Text = if contains(source, &cs("\n    ")) || !contains(source, &cs("\n\t")) { cs("    ") } else { cs("\t") };
                let mut shapes = vec![t.clone()];
                let flipped = flip(&t);
                if flipped != t {
                    shapes.push(flipped);
                }
                for shape in shapes {
                    let rendered = render(&shape, &make, &indent, &step);
                    let mut body: &[char] = &rendered;
                    while body.last() == Some(&'\n') {
                        body = &body[..body.len() - 1];
                    }
                    let body = lstrip(body);
                    let mut text = source[..a].to_vec();
                    text.extend(body);
                    text.extend(&source[d..]);
                    if text != source && !out.iter().any(|(_, t)| *t == text) {
                        out.push((family.to_string(), text));
                    }
                }
            }
        }
    }
    let _: Option<(Edit, &[char])> = None;
    let _ = rstrip;
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_assign_call_arms.variants" => match variants(&text(a[0]), &text(a[1])) {
            Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".to_string()),
        },
        _ => None,
    }
}
