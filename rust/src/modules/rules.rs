//! rules.py: declarative repair rules (a repair written as JSON). Ported: the matching engine (`apply`: gate, sites, `where`
//! guards, templates, the prepended prototype, the child list), `_asm_has`, `_fail_on_repeated_group` and `_expand`.
//! Left to Python (and why): loading and validating rule files (`problems`, `compile_rule`, `files`, `signature`, `_load`,
//! `repairs`, `repair`: they read JSON, the file system and the environment, and build `inspect.Signature` objects for the
//! registry), and the error sentences of `problems` (they quote Python's `re.error` text).
//! `apply` takes the rule already compiled: Rust cannot hold Python's `Rule`, so `RuleSpec` carries the same fields as strings
//! (`pattern` is the *unexpanded* `match`, `@IDENT@`/`@INTEGER@` are expanded here as `_expand` does). The Python generator's
//! WRAPPERS build the real `Rule` from the same fields. A pattern pyre cannot compile hands the call back (`None`).
use super::csource::find;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::pyre::{Regex, MULTILINE};

type Text = Vec<char>;

pub const MAX_BODY: usize = 400_000;
pub const INTEGER: &str = r"(?:s8|u8|s16|u16|s32|u32|int|short|char|unsigned\s+(?:int|short|char)|signed\s+(?:int|short|char))";

/// `_expand`.
pub fn expand(pattern: &str) -> String {
    pattern.replace("@IDENT@", IDENT).replace("@INTEGER@", INTEGER)
}

/// `_fail_on_repeated_group`.
pub fn fail_on_repeated_group(pattern: &[char]) -> bool {
    let counted = re(r"[+*]|\{\d+(,\d*)?\}");
    let (mut opens, mut repeats): (Vec<usize>, Vec<bool>) = (vec![], vec![]);
    let (mut escaped, mut in_class) = (false, false);
    let mut index = 0;
    while index < pattern.len() {
        let c = pattern[index];
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if in_class {
            in_class = c != ']';
        } else if c == '[' {
            in_class = true;
        } else if c == '(' {
            opens.push(index);
            repeats.push(false);
        } else if c == ')' && !opens.is_empty() {
            opens.pop();
            let inner = repeats.pop().unwrap();
            let repeated = counted.match_at(slice(pattern, index + 1, pattern.len()), 0).is_some();
            if inner && repeated {
                return true;
            }
            if !repeats.is_empty() && (inner || repeated) {
                *repeats.last_mut().unwrap() = true;
            }
        } else if c == '+' || c == '*' || (c == '{' && counted.match_at(slice(pattern, index, pattern.len()), 0).is_some()) {
            if let Some(last) = repeats.last_mut() {
                *last = true;
            }
        }
        index += 1;
    }
    false
}

/// One `asm_has` entry: `op` alternatives, an optional operand count, and the operand texts `arg0..arg3` that must match.
#[derive(Clone, Debug)]
pub struct AsmItem {
    pub ops: Vec<Text>,
    pub argc: Option<usize>,
    pub args: [Option<Text>; 4],
}

/// `_asm_has(asm, wanted)`.
pub fn asm_has(asm: &[char], wanted: &[AsmItem]) -> bool {
    let line_re = re(r"\*/\s*(?P<op>[a-z.]+)\s+(?P<args>[^\n]*)$");
    for line in super::csource::splitlines(asm) {
        let Some(m) = line_re.search(line, 0) else { continue };
        let op = &line[m[2].unwrap()..m[3].unwrap()];
        let args: Vec<&[char]> = line[m[4].unwrap()..m[5].unwrap()].split(|&c| c == ',').map(strip).collect();
        for item in wanted {
            if item.ops.iter().any(|o| o.as_slice() == op)
                && item.argc.map_or(true, |n| n == args.len())
                && item.args.iter().enumerate().all(|(k, want)| match want {
                    None => true,
                    Some(w) => k < args.len() && args[k] == w.as_slice(),
                })
            {
                return true;
            }
        }
    }
    false
}

/// A `where` guard: `group_equals_any` (`others` = the groups compared with) or `declared_type`.
#[derive(Clone, Debug)]
pub struct Guard {
    pub equals_any: bool,
    pub group: String,
    pub others: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct SiteSpec {
    pub pattern: String,
    pub guards: Vec<Guard>,
    pub template: Text,
}

/// The fields of a compiled `Rule` that `apply` reads.
#[derive(Clone, Debug)]
pub struct RuleSpec {
    pub gate: Vec<Vec<AsmItem>>,
    pub sites: Vec<SiteSpec>,
    pub prepend: Option<(Text, Text)>,
    pub all_family: Text,
    /// (family, when_sites_over, max), `{}` in Python when there is no `each`.
    pub each: Option<(Text, usize, usize)>,
}

fn integer_declared(part: &View, name: &[char], top: usize) -> bool {
    let pattern = format!(r"\b{INTEGER}\s+{}\s*[;,=)\[]", escape(name).iter().collect::<String>());
    super::rx(&[&cs(&pattern)], 0).search(slice(&part.clean, top, part.end), 0).is_some()
}

fn group_text<'a>(t: &'a [char], hit: &[Option<usize>], names: &std::collections::HashMap<String, usize>, group: &str) -> Option<&'a [char]> {
    let k = *names.get(group)?;
    match (hit[2 * k], hit[2 * k + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => Some(&t[0..0]),
    }
}

/// `apply(rule, source, name, asm, header)`: `[(family, source)]`; `None` when a pattern is one pyre cannot compile.
pub fn apply(rule: &RuleSpec, source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let mut compiled: Vec<(Regex, &SiteSpec)> = vec![];
    for site in &rule.sites {
        let pattern: Text = cs(&expand(&site.pattern));
        compiled.push((Regex::new(&pattern, MULTILINE).ok()?, site));
    }
    let prepend = match &rule.prepend {
        Some((p, t)) => Some((Regex::new(p, MULTILINE).ok()?, t)),
        None => None,
    };
    if rule.gate.iter().any(|entry| !asm_has(asm, entry)) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if part.end - part.opening > MAX_BODY {
        return Some(vec![]);
    }
    let top = find(source, name)?.0;
    let top = source[..top.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let template_re = re(r"\{(\w+)(?::(strip))?\}");
    let (mut found, mut taken): (Vec<Edit>, Vec<(usize, usize)>) = (vec![], vec![]);
    for (pattern, site) in &compiled {
        for hit in finditer(pattern, &part.clean, part.opening, part.end) {
            let start = hit[0].unwrap();
            if taken.iter().any(|&(a, b)| a <= start && start < b) {
                continue;
            }
            let holds = site.guards.iter().all(|g| {
                let value = strip(group_text(&part.clean, &hit, &pattern.names, &g.group).unwrap_or(&[]));
                if g.equals_any {
                    g.others.iter().any(|o| strip(group_text(&part.clean, &hit, &pattern.names, o).unwrap_or(&[])) == value)
                } else {
                    integer_declared(&part, value, top)
                }
            });
            if !holds {
                continue;
            }
            let mut out: Text = vec![];
            let mut at = 0;
            for t in finditer(&template_re, &site.template, 0, site.template.len()) {
                out.extend_from_slice(&site.template[at..t[0].unwrap()]);
                let gname: String = site.template[t[2].unwrap()..t[3].unwrap()].iter().collect();
                let text = group_text(&part.clean, &hit, &pattern.names, &gname).unwrap_or(&[]);
                out.extend_from_slice(if t[4].is_some() { strip(text) } else { text });
                at = t[1].unwrap();
            }
            out.extend_from_slice(&site.template[at..]);
            found.push((start, hit[1].unwrap(), out));
            taken.push((start, hit[1].unwrap()));
        }
    }
    found.sort();
    if found.is_empty() {
        return Some(vec![]);
    }
    let mut proto: Vec<Edit> = vec![];
    if let Some((p, text)) = &prepend {
        let mut hay = source.to_vec();
        hay.push('\n');
        hay.extend_from_slice(header);
        if p.search(&hay, 0).is_none() {
            proto.push((top, top, (*text).clone()));
        }
    }
    let family = |t: &Text| t.iter().collect::<String>();
    let mut out = vec![];
    if !rule.all_family.is_empty() {
        let mut edits = found.clone();
        edits.extend(proto.iter().cloned());
        out.push((family(&rule.all_family), edit(source, &edits)));
    }
    if let Some((fam, over, most)) = &rule.each {
        if found.len() > *over {
            for site in found.iter().take(*most) {
                let mut edits = vec![site.clone()];
                edits.extend(proto.iter().cloned());
                out.push((family(fam), edit(source, &edits)));
            }
        }
    }
    Some(out)
}

// ---- wire format ---------------------------------------------------------------------------------------------------

fn opt_text(a: &str) -> Option<Text> {
    if a == "none" { None } else { Some(super::fmt::text(a)) }
}

fn asm_items(a: &str) -> Vec<AsmItem> {
    use super::fmt::*;
    items(a)
        .into_iter()
        .map(|it| {
            let f = items(it);
            AsmItem {
                ops: items(f[0]).into_iter().map(text).collect(),
                argc: if f[1] == "none" { None } else { Some(int(f[1]) as usize) },
                args: [opt_text(f[2]), opt_text(f[3]), opt_text(f[4]), opt_text(f[5])],
            }
        })
        .collect()
}

fn spec_from(a: &[&str]) -> RuleSpec {
    use super::fmt::*;
    RuleSpec {
        gate: items(a[0]).into_iter().map(asm_items).collect(),
        sites: items(a[1])
            .into_iter()
            .map(|site| {
                let f = items(site);
                SiteSpec {
                    pattern: text(f[0]).iter().collect(),
                    guards: items(f[1])
                        .into_iter()
                        .map(|g| {
                            let p = items(g);
                            Guard {
                                equals_any: text(p[0]).iter().collect::<String>() == "group_equals_any",
                                group: text(p[1]).iter().collect(),
                                others: items(p[2]).into_iter().map(|o| text(o).iter().collect()).collect(),
                            }
                        })
                        .collect(),
                    template: text(f[2]),
                }
            })
            .collect(),
        prepend: if a[2] == "none" {
            None
        } else {
            let p = items(a[2]);
            Some((text(p[0]), text(p[1])))
        },
        all_family: text(a[3]),
        each: if a[4] == "none" {
            None
        } else {
            let p = items(a[4]);
            Some((text(p[0]), int(p[1]) as usize, int(p[2]) as usize))
        },
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "rules._fail_on_repeated_group" => Some(b(fail_on_repeated_group(&text(a[0])))),
        "rules._asm_has" => Some(b(asm_has(&text(a[0]), &asm_items(a[1])))),
        // apply(source, name, asm, header, gate, sites, prepend, all_family, each)
        "rules.apply" => {
            let spec = spec_from(&a[4..9]);
            let got = apply(&spec, &text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]))?;
            Some(list(&got, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
