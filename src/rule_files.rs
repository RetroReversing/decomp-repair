//! Declarative repair rules, the part that reads them: a repair written as a JSON file instead of a module. The matching
//! engine is `modules::rules::apply`; this file reads, validates and lists the files (rules.py's `problems`, `compile_rule`,
//! `directories`, `files`, `_load`, `loaded`, `skipped`, `repairs`), so a rule an agent writes into a folder is a repair.
//!
//! Where rules come from (the first file with an id wins; a second file with the same id is reported, not run):
//! - the rules shipped with the library (`rules/*.json`, compiled into the binary, labelled `builtin:rules/<name>.json`). When
//!   `DECOMP_REPAIR_SHIPPED_RULES` names a folder with rule files in it, those are the shipped rules instead of the compiled
//!   ones (same labels, same precedence): a release that changes only `rules/` then needs no new build of the library;
//! - every folder in the `DECOMP_REPAIR_RULES` environment variable (separated like PATH).
//! A file that is not a valid rule is skipped and listed by `Loaded::skipped` with a sentence saying why; it never stops the
//! others. The sentences are Python's, word for word, and the tests compare them with the recorded Python answers. The
//! differences, all in text a rule author reads: a pattern the regex engine refuses is described with `pyre`'s words (Python's
//! `re.error` adds ` at position N`), and a `where` guard naming a group with a list or an object (Python raised `TypeError`
//! and stopped the whole load) is a sentence here.
//!
//! The rule (schema 1) is documented in `rules/abs_idiom.json` and in the module doc of `modules/rules.rs`. Limits, so a rule
//! from an agent cannot hang or flood a caller: a match pattern is at most 2,000 characters and has no repeated repeating
//! group (`(a+)+`), a rule has at most 10 sites, 4 `where` guards a site and 24 children, and a function longer than 400,000
//! characters is left alone.
//!
//! No rule child takes from a call an argument the target may pass it (`modules::call_slots::keeps`, read off the listing),
//! and none gives one an argument the target never sets (`gains_fit`):
//! such a child is one instruction closer and calls its callee wrongly. A rule whose own guard says an argument register is
//! junk is held to it too: a value set for a call and read by nothing before it can only be an argument.
use crate::json::{self, Json};
use crate::modules::call_slots;
use crate::modules::pattern_repairs::{finditer, re};
use crate::modules::rules::{self, AsmItem, BodyGuard, Guard, MemberOffset, Place, RowTable, RuleSpec, SiteSpec};
use crate::pyre::{Regex, MULTILINE};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

pub const SCHEMA: i64 = 1;
pub const ENVIRONMENT: &str = "DECOMP_REPAIR_RULES";
/// The folder that stands in for the compiled-in shipped rules: a caller that installs a release whose Rust is unchanged keeps
/// its built library and points this at the release's `rules/`.
pub const SHIPPED_ENVIRONMENT: &str = "DECOMP_REPAIR_SHIPPED_RULES";
pub const PREFIX: &str = "rule:";
pub const LANES: [&str; 3] = ["draft", "beam", "local"];
pub const ARCHS: [&str; 4] = ["mips", "ppc", "x86", "arm"];
pub const MAX_PATTERN: usize = 2000;
/// Ten since a rule that reads a packet in eight spellings also retypes the parameter and restarts the loop's cursor.
pub const MAX_SITES: usize = 10;
/// Twelve since a copy of two members guards both records, the listing and both temporaries.
pub const MAX_WHERE: usize = 12;
/// The most `substitute` entries of one site.
pub const MAX_SUBSTITUTE: usize = 4;
pub const MAX_CHILDREN: usize = 24;
pub const MAX_EACH: usize = 16;
/// `children.nested`: how often a rule may run on its own child. A site nested five deep in others of its rule is rare.
pub const MAX_PASSES: usize = 6;
const OPERANDS: [&str; 4] = ["arg0", "arg1", "arg2", "arg3"];
/// Sorted, as Python's `sorted(KEYS)` lists them in the sentence about unknown keys.
const KEYS: [&str; 11] = [
    "archs", "children", "description", "families", "gate", "id", "lanes", "order", "prepend_unless_declared", "schema", "sites",
];

// `BUNDLED`: the rules shipped with the library, (file name, text) sorted by file name. The build script writes it from
// `rules/*.json`, so shipping a rule is adding its file: no Rust to edit. With `DECOMP_REPAIR_LOOSE_RULES=1` at build
// time it is empty and `LOOSE_RULES` is the checkout's `rules/`, read when the library runs.
include!(concat!(env!("OUT_DIR"), "/rules_generated.rs"));

/// The label of a shipped rule's file in `source` fields and sentences.
pub const BUILTIN_PREFIX: &str = "builtin:rules/";

fn repr_list(items: &[&str]) -> String {
    format!("[{}]", items.iter().map(|s| json::str_repr(s)).collect::<Vec<_>>().join(", "))
}

fn is_name(s: &str) -> bool {
    // NAME = [a-z][a-z0-9_]{0,63}\Z
    let n = s.chars().count();
    let mut chars = s.chars();
    matches!(chars.next(), Some('a'..='z')) && n <= 64 && chars.all(|c| matches!(c, 'a'..='z' | '0'..='9' | '_'))
}

fn is_mnemonic(s: &str) -> bool {
    // [a-z][a-z0-9.]* , fullmatch
    let mut chars = s.chars();
    matches!(chars.next(), Some('a'..='z')) && chars.all(|c| matches!(c, 'a'..='z' | '0'..='9' | '.'))
}

fn keys(v: &Json) -> BTreeSet<&str> {
    v.as_object().map(|o| o.iter().map(|(k, _)| k.as_str()).collect()).unwrap_or_default()
}

fn compile(pattern: &str) -> Result<Regex, String> {
    Regex::new(&pattern.chars().collect::<Vec<_>>(), MULTILINE)
}

/// What is wrong with `rule` (a parsed JSON value), as sentences a rule's author can act on; empty when it is fine.
/// `None` where the Python raised (a guard group that is a list or an object): `problems` makes a sentence of that.
pub fn problems_checked(rule: &Json) -> Option<Vec<String>> {
    let Json::Object(members) = rule else { return Some(vec!["a rule is a JSON object".into()]) };
    let mut out: Vec<String> = vec![];
    let unknown: Vec<&str> = {
        let mut u: Vec<&str> = members.iter().map(|(k, _)| k.as_str()).filter(|k| !KEYS.contains(k)).collect();
        u.sort();
        u
    };
    if !unknown.is_empty() {
        out.push(format!("unknown keys {}: a rule has only {}", repr_list(&unknown), repr_list(&KEYS)));
    }
    // `rule.get('schema') != 1`: 1, 1.0 and true all equal 1 in Python
    let schema_ok = match rule.get("schema") {
        Some(Json::Int(1)) | Some(Json::Bool(true)) => true,
        Some(Json::Float(f)) => *f == 1.0,
        _ => false,
    };
    if !schema_ok {
        out.push(format!("\"schema\" must be {SCHEMA}"));
    }
    if !rule.get("id").and_then(Json::as_str).map_or(false, is_name) {
        out.push("\"id\" must be a lower-case name (letters, digits and underscores, starting with a letter)".into());
    }
    let mut families: Vec<&str> = vec![];
    match rule.get("families").and_then(Json::as_array) {
        Some(list) if !list.is_empty() && list.iter().all(|f| f.as_str().map_or(false, is_name)) => {
            families = list.iter().filter_map(Json::as_str).collect();
        }
        _ => out.push("\"families\" must list the lower-case family names the children are labelled with".into()),
    }
    for (key, allowed) in [("archs", &ARCHS[..]), ("lanes", &LANES[..])] {
        let good = match rule.get(key) {
            None => true,
            Some(Json::Array(items)) => items.iter().all(|i| i.as_str().map_or(false, |s| allowed.contains(&s))),
            Some(_) => false,
        };
        if !good {
            out.push(format!("\"{key}\" must be a list with only {}", repr_list(allowed)));
        }
    }
    if let Some(order) = rule.get("order") {
        if !order.is_int() {
            out.push("\"order\" must be an integer".into());
        }
    }
    match rule.get("gate") {
        None => {}
        Some(Json::Array(entries)) => entries.iter().for_each(|e| out.extend(gate_problems(Some(e)))),
        Some(_) => out.extend(gate_problems(None)),
    }
    let mut site_count = 0;
    // the groups of every site's "match"
    let mut earlier: BTreeSet<String> = BTreeSet::new();
    match rule.get("sites") {
        Some(Json::Array(sites)) if (1..=MAX_SITES).contains(&sites.len()) => {
            site_count = sites.len();
            for (number, site) in sites.iter().enumerate() {
                for text in site_problems(site)?.into_iter().chain(same_problems(site, &earlier)) {
                    out.push(format!("site {}: {text}", number + 1));
                }
                let pattern = site.get("match").and_then(Json::as_str).unwrap_or("");
                if let Ok(compiled) = compile(&rules::expand(pattern)) {
                    earlier.extend(compiled.names.keys().cloned());
                }
            }
        }
        _ => out.push(format!("\"sites\" must list 1 to {MAX_SITES} sites")),
    }
    let _ = site_count;
    match rule.get("prepend_unless_declared") {
        None | Some(Json::Null) => {}
        Some(p) => {
            out.extend(prepend_problems(p));
            for key in ["pattern", "text"] {
                let text = chars(p.get(key).and_then(Json::as_str).unwrap_or(""));
                for m in crate::modules::pattern_repairs::re(rules::SAME_TEXT).find_all(&text) {
                    let name: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
                    if !earlier.contains(&name) {
                        out.push(format!("\"prepend_unless_declared\" names {{same:{name}}}, which no \"match\" has a group for"));
                    }
                }
            }
        }
    }
    out.extend(children_problems(rule.get("children"), &families));
    let has_required = rule.get("sites").and_then(Json::as_array).is_some_and(|s| s.iter().any(|s| s.get("required") == Some(&Json::Bool(true))));
    if has_required && rule.get("children").and_then(|c| c.get("each")).is_some_and(|e| *e != Json::Null) {
        out.push("a rule with a \"required\" site has no \"children.each\": one other site alone would go without it".into());
    }
    let has_present = rule.get("sites").and_then(Json::as_array).is_some_and(|s| s.iter().any(|s| s.get("present") == Some(&Json::Bool(true))));
    if has_present && rule.get("children").and_then(|c| c.get("each")).is_some_and(|e| *e != Json::Null) {
        out.push("a rule with a \"present\" site has no \"children.each\": that site alone changes nothing".into());
    }
    let whole = |key: &str| rule.get("sites").and_then(Json::as_array).is_some_and(|s| s.iter().any(|s| s.get(key).is_some()));
    if (whole("companion") || whole("must_vanish")) && rule.get("children").and_then(|c| c.get("each")).is_some_and(|e| *e != Json::Null) {
        out.push("a rule with a \"companion\" or a \"must_vanish\" site has no \"children.each\": one site alone would go without the others".into());
    }
    let agrees = rule.get("sites").and_then(Json::as_array).is_some_and(|s| s.iter().any(|s| !same_names(s).is_empty()));
    if agrees && rule.get("children").and_then(|c| c.get("each")).is_some_and(|e| *e != Json::Null) {
        out.push("a rule with a \"@SAME:\" or \"{same:}\" site has no \"children.each\": that site would go without the one it agrees with".into());
    }
    if rule.get("children").is_some_and(|c| c.get("cross").is_some()) {
        let sites = rule.get("sites").and_then(Json::as_array).unwrap_or(&[]);
        if sites.len() < 2 {
            out.push("\"children.cross\" needs two sites or more: it takes one edit of each".into());
        }
        if agrees || whole("row_table") || whole("must_vanish") {
            out.push("a rule with \"children.cross\" has no \"@SAME:\", \"{same:}\", \"row_table\" or \"must_vanish\" site: those need edits the choice may leave out".into());
        }
    }
    let has_rows = rule.get("sites").and_then(Json::as_array).is_some_and(|s| s.iter().any(|s| s.get("row_table").is_some()));
    if has_rows && rule.get("children").and_then(|c| c.get("each")).is_some_and(|e| *e != Json::Null) {
        out.push("a \"row_table\" rule has no \"children.each\": one read alone would not fit the retyped table".into());
    }
    Some(out)
}

/// `problems`, with a sentence where the Python raised.
pub fn problems(rule: &Json) -> Vec<String> {
    problems_checked(rule).unwrap_or_else(|| vec!["a \"where\" guard names a group that is not a string".into()])
}

fn gate_problems(entry: Option<&Json>) -> Vec<String> {
    let bad = || vec!["each \"gate\" entry must be {\"asm_has\": [instruction, ...]} or {\"not_one_branch_per_condition\": true}".to_string()];
    let Some(entry @ Json::Object(_)) = entry else { return bad() };
    if keys(entry) == BTreeSet::from(["not_one_branch_per_condition"]) {
        return if entry.get("not_one_branch_per_condition") == Some(&Json::Bool(true)) { vec![] } else { bad() };
    }
    let (true, Some(Json::Array(items))) = (keys(entry) == BTreeSet::from(["asm_has"]), entry.get("asm_has")) else { return bad() };
    if items.is_empty() {
        return bad();
    }
    let mut out = vec![];
    for item in items {
        match item {
            Json::Str(s) => {
                if !is_mnemonic(s) {
                    out.push(format!("\"asm_has\" instruction {} must be a lower-case mnemonic", json::str_repr(s)));
                }
            }
            Json::Object(_) => {
                let op = item.get("op");
                let ops: Vec<Option<&Json>> = match op {
                    Some(Json::Array(list)) => list.iter().map(Some).collect(),
                    other => vec![other],
                };
                let extra = keys(item).iter().any(|k| *k != "op" && *k != "argc" && !OPERANDS.contains(k));
                let all_mnemonics = ops.iter().all(|o| o.and_then(|j| j.as_str()).map_or(false, is_mnemonic));
                if ops.is_empty() || !all_mnemonics || extra {
                    out.push(format!(
                        "\"asm_has\" entry {} needs \"op\" (a mnemonic or a list) and only \"argc\", {}",
                        item.repr(),
                        repr_list(&OPERANDS)
                    ));
                }
            }
            other => out.push(format!("\"asm_has\" entry {} must be a mnemonic or an object", other.repr())),
        }
    }
    out
}

/// Python's `TEMPLATE.finditer(template)` names: the `{name}` and `{name:strip}` slots of a replacement.
fn template_names(template: &[char]) -> BTreeSet<String> {
    let slot = re(r"\{(\w+)(?::(strip))?\}");
    finditer(&slot, template, 0, template.len())
        .iter()
        .map(|m| template[m[2].unwrap()..m[3].unwrap()].iter().collect())
        .collect()
}

const IN_SHAPE: &str = "\"in\" must be \"body\" (the function's body, the default), \"signature\" (its parameter list), \"declarations\" \
(everything before its definition), \"return_type\" (its definition up to its name), \"helpers\" (the bodies of the static or \
inline functions of the file that it calls) or \"macros\" (the replacement text of the file's function-like macros that it uses)";

fn site_problems(site: &Json) -> Option<Vec<String>> {
    let shape = "a site is {\"match\": regex, \"where\": [guards], \"replace\": template}".to_string();
    let k = keys(site);
    if !matches!(site, Json::Object(_)) || !k.is_subset(&BTreeSet::from(["match", "where", "replace", "in", "row_table", "drop_unused", "required", "declare", "companion", "present", "must_vanish", "nearest", "inline_reads", "spare_local", "unset_local", "substitute", "literals", "declare_above", "stage_before_nearest", "sort_statements"])) || !(k.contains("match") && k.contains("replace")) {
        return Some(vec![shape]);
    }
    let (Some(Json::Str(pattern)), Some(Json::Str(template))) = (site.get("match"), site.get("replace")) else {
        return Some(vec!["\"match\" and \"replace\" must be strings".into()]);
    };
    if pattern.is_empty() {
        return Some(vec!["\"match\" and \"replace\" must be strings".into()]);
    }
    if pattern.chars().count() > MAX_PATTERN {
        return Some(vec![format!("\"match\" is longer than {MAX_PATTERN} characters")]);
    }
    let expanded = rules::expand(pattern);
    let mut compiled = match compile(&expanded) {
        Ok(c) => c,
        Err(error) => return Some(vec![format!("\"match\" is not a valid regular expression: {error}")]),
    };
    // the balanced tokens nest repeats on purpose (and cannot run away): the author's own pattern is what is checked
    let written = pattern.replace("@PARENS@", "x").replace("@BODY@", "x");
    let chars: Vec<char> = rules::expand(&written).chars().collect();
    if rules::fail_on_repeated_group(&chars) {
        return Some(vec!["\"match\" repeats a group that itself repeats (like (a+)+), which can run for ever: write it without".into()]);
    }
    if compiled.match_at(&[], 0).is_some() {
        return Some(vec!["\"match\" matches the empty text".into()]);
    }
    if let Some(place) = site.get("in") {
        if place.as_str().and_then(Place::named).is_none() {
            return Some(vec![IN_SHAPE.into()]);
        }
    }
    let template: Vec<char> = template.chars().collect();
    let mut nearest = vec![];
    if let Some(spec) = site.get("nearest") {
        let (found, lent) = nearest_problems(spec, &compiled);
        nearest = found;
        // only the names are asked for below: empty groups at the end stand for the ones the nearest match lends
        let lent: String = lent.iter().map(|name| format!("(?P<{name}>)")).collect();
        if let Ok(both) = compile(&format!("{expanded}{lent}")) {
            compiled = both;
        }
        if site.get("in").and_then(Json::as_str).is_some_and(|place| place != "body") {
            nearest.push("\"nearest\" is for a site in the body".into());
        }
    }
    for key in ["spare_local", "unset_local"] {
        let Some(spec) = site.get(key) else { continue };
        let text = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("");
        let (name, wanted) = (text("as"), text("type"));
        let like = key == "spare_local" && keys(spec) == BTreeSet::from(["as", "like"]) && compiled.names.contains_key(text("like"));
        let good = matches!(spec, Json::Object(_))
            && is_name(name)
            && !compiled.names.contains_key(name)
            && (like || keys(spec) == BTreeSet::from(["as", "type"]))
            && (like || !wanted.is_empty())
            && wanted.chars().count() <= MAX_PATTERN
            && compile(wanted).is_ok()
            && !rules::fail_on_repeated_group(&self::chars(wanted));
        if !good {
            nearest.push(format!("\"{key}\" is {{\"as\": a lower-case name \"match\" has no group for, \"type\": regex}}: the declaration of a local with its name taken out, as `s32`{}", if key == "spare_local" { "; or \"like\": a group of \"match\" that names a local, for one declared as it is" } else { "" }));
        } else if site.get("in").and_then(Json::as_str).is_some_and(|place| place != "body") {
            nearest.push(format!("\"{key}\" is for a site in the body"));
        } else {
            // as for `nearest`: only the names are asked for below
            let mut names: Vec<(&String, &usize)> = compiled.names.iter().collect();
            names.sort_by_key(|(_, &k)| k);
            let lent: String = names.iter().map(|(n, _)| n.as_str()).chain([name]).map(|n| format!("(?P<{n}>)")).collect();
            if let Ok(both) = compile(&format!("x{lent}")) {
                compiled = both;
            }
        }
    }
    let mut out: Vec<String> = nearest
        .into_iter()
        .chain(template_names(&template)
        .into_iter()
        .filter(|name| !compiled.names.contains_key(name))
        .map(|name| format!("\"replace\" names {{{name}}}, which \"match\" has no group for")))
        .collect();
    for key in ["required", "companion", "present", "literals"] {
        if site.get(key).is_some_and(|v| !matches!(v, Json::Bool(_))) {
            out.push(format!("\"{key}\" is true or false"));
        }
    }
    if let Some(gone) = site.get("must_vanish") {
        if !gone.as_array().is_some_and(|g| !g.is_empty() && g.iter().all(|g| group_known(g, &compiled))) {
            out.push("\"must_vanish\" lists groups of the pattern that name the locals the child must no longer use".into());
        }
    }
    if let Some(declare) = site.get("declare") {
        match declare.as_str() {
            Some(text) if !text.trim().is_empty() && text.trim_end().ends_with(';') && !text.contains('\n') => {
                let names: Vec<String> = template_names(&text.chars().collect::<Vec<char>>())
                    .into_iter()
                    .filter(|name| !compiled.names.contains_key(name))
                    .collect();
                out.extend(names.into_iter().map(|name| format!("\"declare\" names {{{name}}}, which \"match\" has no group for")));
                if site.get("in").and_then(Json::as_str).is_some_and(|place| place != "body") {
                    out.push("\"declare\" is for a site in the body".into());
                }
            }
            _ => out.push("\"declare\" is one line declaring a local, ending in `;` (`u8 *p = {base} + {k};`)".into()),
        }
    }
    if let Some(line) = site.get("declare_above") {
        match line.as_str() {
            Some(text) if (text.trim_end().ends_with(';') || text.starts_with("static inline ") && text.trim_end().ends_with('}')) && !text.contains('\n') => {
                let names: Vec<String> = template_names(&self::chars(text)).into_iter().filter(|name| !compiled.names.contains_key(name)).collect();
                out.extend(names.into_iter().map(|name| format!("\"declare_above\" names {{{name}}}, which \"match\" has no group for")));
            }
            _ => out.push("\"declare_above\" is one line put before the function, ending in `;` (`extern u8 D_{=hex(a) + k:08X}[];`), or a whole `static inline` function".into()),
        }
    }
    if let Some(line) = site.get("stage_before_nearest") {
        match line.as_str() {
            Some(text) if !text.trim().is_empty() && text.trim_end().ends_with(';') && !text.contains('\n') && site.get("nearest").is_some() => {
                let names: Vec<String> = template_names(&self::chars(text)).into_iter().filter(|name| !compiled.names.contains_key(name)).collect();
                out.extend(names.into_iter().map(|name| format!("\"stage_before_nearest\" names {{{name}}}, which neither \"match\" nor \"nearest\" has a group for")));
            }
            _ => out.push("\"stage_before_nearest\" is one statement, ending in `;`, put on a line before the one the site's \"nearest\" match starts (`__n = {num};`), so the site needs a \"nearest\"".into()),
        }
    }
    if let Some(list) = site.get("substitute") {
        out.extend(substitute_problems(list, &compiled, site.get("in").and_then(Json::as_str).is_none_or(|place| place == "body")));
    }
    if let Some(spec) = site.get("sort_statements") {
        out.extend(sort_statements_problems(spec, site, &compiled));
    }
    if let Some(spec) = site.get("inline_reads") {
        let known = |key: &str| spec.get(key).is_some_and(|g| group_known(g, &compiled));
        let steady = spec.get("steady").is_none_or(|s| matches!(s, Json::Bool(true)));
        let shape = matches!(spec, Json::Object(_)) && keys(spec).into_iter().filter(|k| *k != "steady").eq(["local", "value"]);
        if !(shape && steady && known("local") && known("value")) {
            out.push("\"inline_reads\" is {\"local\": g, \"value\": g} with groups the pattern has: the statement's local and its value; \"steady\": true beside them when the value is a member nothing may change before the last use".into());
        }
    }
    if let Some(drop) = site.get("drop_unused") {
        let groups = drop.as_array().filter(|g| !g.is_empty() && g.iter().all(|g| group_known(g, &compiled)));
        if groups.is_none() {
            out.push("\"drop_unused\" lists groups of the pattern that name the locals the site folds away".into());
        }
    }
    if let Some(rows) = site.get("row_table") {
        let k = keys(rows);
        let known = |key: &str| rows.get(key).is_some_and(|g| group_known(g, &compiled));
        let shape = matches!(rows, Json::Object(_)) && k.is_subset(&BTreeSet::from(["element", "row", "table"]));
        if !(shape && known("table") && known("row") && (!k.contains("element") || known("element"))) {
            out.push("\"row_table\" is {\"table\": g, \"row\": g, \"element\": g (optional)} with groups the pattern has".into());
        } else if site.get("in").and_then(Json::as_str).is_some_and(|place| place != "body") {
            out.push("\"row_table\" is for a site in the body".into());
        }
    }
    let guards: &[Json] = match site.get("where") {
        None => &[],
        Some(Json::Array(g)) if g.len() <= MAX_WHERE => g,
        Some(_) => {
            out.push(format!("\"where\" must be a list of at most {MAX_WHERE} guards"));
            return Some(out);
        }
    };
    for guard in guards {
        out.extend(guard_problems(guard, &compiled)?);
    }
    let typed = |name: &str| {
        guards.iter().any(|g| {
            ["declared_as", "member_declared_as", "offset_of_member"].iter().any(|k| g.get(k).and_then(|spec| spec.get("type")).and_then(Json::as_str).is_some_and(|p| p.contains(&format!("(?P<{name}>"))))
                || ["offset_of_member", "size_of"].iter().any(|k| g.get(k).and_then(|spec| spec.get("as")).and_then(Json::as_str) == Some(name))
                || g.get("offset_of_member").and_then(|spec| spec.get("stride_as")).and_then(Json::as_str) == Some(name)
        })
    };
    let number = |name: &str| {
        // `{same:name}` is checked against the earlier sites (`same_problems`)
        name.starts_with("same:")
            || compiled.names.contains_key(name)
            || guards.iter().any(|g| g.get("asm_matches").and_then(Json::as_str).is_some_and(|p| p.contains(&format!("(?P<{name}>"))))
    };
    for offset in guards.iter().filter_map(|g| g.get("member_at").and_then(|spec| spec.get("offset")).and_then(Json::as_str)) {
        for name in crate::int_expr::names(offset, false).unwrap_or_default() {
            if !number(&name) && !typed(&name) {
                out.push(format!("\"member_at\" names {name}, which the site does not capture"));
            }
        }
    }
    for condition in guards.iter().filter_map(|g| g.get("number_holds").and_then(Json::as_str)) {
        for name in crate::int_expr::names(condition, true).unwrap_or_default() {
            if !number(&name) && !typed(&name) {
                out.push(format!("\"number_holds\" names {name}, which the site does not capture"));
            }
        }
    }
    let text = &rules::same_as_ones(&template);
    for m in crate::modules::pattern_repairs::finditer(&crate::modules::pattern_repairs::re(rules::COMPUTED), &text, 0, text.len()) {
        let expression: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
        if !crate::int_expr::names(&expression, false).is_some_and(|names| names.iter().all(|n| number(n) || typed(n))) {
            out.push(format!("\"replace\" has {{={expression}}}, which is not arithmetic on groups the site captures"));
        }
    }
    // the lines a site adds, and what a `substitute` entry writes (its own pattern's groups count there too)
    let mut lines: Vec<(&str, Vec<char>, String)> = vec![];
    for key in ["declare", "declare_above", "stage_before_nearest"] {
        lines.extend(site.get(key).and_then(Json::as_str).map(|text| (key, self::chars(text), String::new())));
    }
    for entry in site.get("substitute").and_then(Json::as_array).unwrap_or(&[]) {
        let text = |key: &str| entry.get(key).and_then(Json::as_str).unwrap_or("");
        lines.push(("substitute", self::chars(text("replace")), text("match").to_string()));
    }
    for (key, text, own) in &lines {
        let text = &rules::same_as_ones(text);
        for m in crate::modules::pattern_repairs::finditer(&crate::modules::pattern_repairs::re(rules::COMPUTED), text, 0, text.len()) {
            let expression: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
            let known = |n: &String| number(n) || typed(n) || own.contains(&format!("(?P<{n}>"));
            if !crate::int_expr::names(&expression, false).is_some_and(|names| names.iter().all(known)) {
                out.push(format!("\"{key}\" has {{={expression}}}, which is not arithmetic on groups the site captures"));
            }
        }
    }
    // `{=expression}` in the pattern of a `substitute` entry: its own groups are what it is about to match
    for entry in site.get("substitute").and_then(Json::as_array).unwrap_or(&[]) {
        let text = &rules::same_as_ones(&self::chars(entry.get("match").and_then(Json::as_str).unwrap_or("")));
        for m in crate::modules::pattern_repairs::finditer(&crate::modules::pattern_repairs::re(rules::COMPUTED), text, 0, text.len()) {
            let expression: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
            if !crate::int_expr::names(&expression, false).is_some_and(|names| names.iter().all(|n| number(n) || typed(n))) {
                out.push(format!("the \"match\" of a \"substitute\" has {{={expression}}}, which is not arithmetic on groups the site captures or its guards lend"));
            }
        }
    }
    // `{=expression}` in an `asm_matches` pattern: arithmetic on the site's groups and what its guards lend
    for pattern in guards.iter().filter_map(|g| g.get("asm_matches").and_then(Json::as_str)) {
        let text = &rules::same_as_ones(&self::chars(pattern));
        for m in crate::modules::pattern_repairs::finditer(&crate::modules::pattern_repairs::re(rules::COMPUTED), text, 0, text.len()) {
            let expression: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
            if !crate::int_expr::names(&expression, false).is_some_and(|names| names.iter().all(|n| compiled.names.contains_key(n.as_str()) || n.starts_with("same:") || typed(n))) {
                out.push(format!("\"asm_matches\" has {{={expression}}}, which is not arithmetic on groups the site captures or its guards lend"));
            }
        }
    }
    for m in crate::modules::pattern_repairs::re(rules::ASM_CAPTURE).find_all(&template) {
        let name: String = template[m[2].unwrap()..m[3].unwrap()].iter().collect();
        let captured = guards.iter().any(|g| g.get("asm_matches").and_then(Json::as_str).is_some_and(|p| p.contains(&format!("(?P<{name}>"))));
        if !captured {
            out.push(format!("\"replace\" names {{asm:{name}}}, which no \"asm_matches\" of the site captures"));
        }
    }
    for key in ["replace", "declare"] {
        let text: Vec<char> = site.get(key).and_then(Json::as_str).unwrap_or("").chars().collect();
        for m in crate::modules::pattern_repairs::re(rules::TYPE_CAPTURE).find_all(&text) {
            let name: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
            let read = guards.iter().any(|g| {
                ["declared_as", "member_declared_as", "offset_of_member", "helper_like", "derives_from"].iter().any(|k| {
                    g.get(k).and_then(|spec| spec.get("type").or_else(|| spec.get("definition")).or_else(|| spec.get("base"))).and_then(Json::as_str).is_some_and(|p| p.contains(&format!("(?P<{name}>")))
                }) || ["member_at", "members_in_a_row"].iter().any(|k| g.get(k).and_then(|spec| spec.get("as")).and_then(Json::as_str) == Some(name.as_str()))
            });
            if !read {
                out.push(format!("\"{key}\" names {{type_of:{name}}}, which no \"declared_as\" or \"member_declared_as\" type, \"helper_like\" definition or \"derives_from\" base, of the site has a group for, and no \"member_at\" lends"));
            }
        }
    }
    Some(out)
}

const SUBSTITUTE_SHAPE: &str = "\"substitute\" is a list of at most 4 {\"group\": a group of \"match\" or \"region\": \"after\", \"before\", \"block\" or \"body\", \"match\": regex with {group} for the site's text, \"replace\": template, \"optional\": true (optional)}: every match in that text is rewritten with the site";

/// `"substitute"`: each entry's shape, its pattern (checked as an `asm_matches` one is) and the names its template asks for.
fn substitute_problems(list: &Json, compiled: &Regex, in_body: bool) -> Vec<String> {
    let Some(entries) = list.as_array().filter(|l| !l.is_empty() && l.len() <= MAX_SUBSTITUTE) else {
        return vec![SUBSTITUTE_SHAPE.into()];
    };
    let mut out = vec![];
    for entry in entries {
        let k = keys(entry);
        let reach = match (entry.get("group"), entry.get("region").and_then(Json::as_str)) {
            (Some(group), None) => group_known(group, compiled),
            (None, Some(region)) => rules::Reach::region(region).is_some(),
            _ => false,
        };
        let shape = matches!(entry, Json::Object(_))
            && k.is_subset(&BTreeSet::from(["group", "region", "match", "replace", "optional"]))
            && reach
            && entry.get("replace").and_then(Json::as_str).is_some()
            && entry.get("optional").is_none_or(|o| matches!(o, Json::Bool(true)));
        if !shape {
            return vec![SUBSTITUTE_SHAPE.into()];
        }
        if entry.get("region").is_some() && !in_body {
            out.push("\"substitute\" with a \"region\" is for a site in the body".into());
        }
        let Some(pattern) = entry.get("match") else { return vec![SUBSTITUTE_SHAPE.into()] };
        let found = asm_matches_problems(pattern, compiled);
        out.extend(found.iter().map(|p| p.replace("\"asm_matches\" is a regex on the target's assembly", "the \"match\" of a \"substitute\" is a regex").replace("\"asm_matches\"", "the \"match\" of a \"substitute\"")));
        if !found.is_empty() {
            continue;
        }
        let pattern = pattern.as_str().unwrap_or("");
        let filled = rules::fill_asm_slots(&rules::numbers_as_ones(&chars(pattern)), |_| vec!['x']);
        let own = match compile(&rules::expand(&filled.iter().collect::<String>())) {
            Ok(own) => own,
            Err(error) => {
                out.push(format!("the \"match\" of a \"substitute\" is not a valid regular expression: {error}"));
                continue;
            }
        };
        for name in own.names.keys().filter(|name| compiled.names.contains_key(*name)) {
            out.push(format!("a \"substitute\" names its group {name} as \"match\" names one of the site's: give it another name"));
        }
        for name in template_names(&chars(entry.get("replace").and_then(Json::as_str).unwrap_or(""))) {
            if !own.names.contains_key(&name) && !compiled.names.contains_key(&name) {
                out.push(format!("the \"replace\" of a \"substitute\" names {{{name}}}, which neither its \"match\" nor the site's has a group for"));
            }
        }
    }
    out
}

const SORT_SHAPE: &str = "\"sort_statements\" is {\"group\": the group of \"match\" that starts the run, \"statement\": regex of one statement, \"by\": at most 4 {\"group\": a group of \"statement\", \"order\": \"first_seen\", \"text\", \"declared\" or \"member\" (with \"of\": the group naming its record's object)}, \"writes\": the group of \"statement\" naming what it writes, \"write\": template (optional)}: the run of such statements is written in that order";

/// `"sort_statements"`: its shape, the statement's pattern and the names its keys and template ask of it.
fn sort_statements_problems(spec: &Json, site: &Json, compiled: &Regex) -> Vec<String> {
    let k = keys(spec);
    let statement = spec.get("statement").and_then(Json::as_str).unwrap_or("");
    let shape = matches!(spec, Json::Object(_))
        && k.is_subset(&BTreeSet::from(["group", "statement", "by", "writes", "write"]))
        && ["group", "statement", "by", "writes"].iter().all(|key| k.contains(key))
        && spec.get("group").is_some_and(|g| group_known(g, compiled))
        && !statement.is_empty()
        && spec.get("writes").and_then(Json::as_str).is_some()
        && spec.get("write").is_none_or(|w| w.as_str().is_some_and(|w| !w.is_empty()))
        && spec.get("by").and_then(Json::as_array).is_some_and(|by| {
            !by.is_empty()
                && by.len() <= 4
                && by.iter().all(|key| {
                    let order = key.get("order").and_then(Json::as_str).and_then(rules::SortOrder::named);
                    matches!(key, Json::Object(_))
                        && keys(key).is_subset(&BTreeSet::from(["group", "order", "of"]))
                        && key.get("group").and_then(Json::as_str).is_some()
                        && order.is_some()
                        && (order == Some(rules::SortOrder::Member)) == key.get("of").is_some()
                        && key.get("of").is_none_or(|of| of.as_str().is_some())
                })
        });
    if !shape {
        return vec![SORT_SHAPE.into()];
    }
    if statement.chars().count() > MAX_PATTERN {
        return vec![format!("the \"statement\" of \"sort_statements\" is longer than {MAX_PATTERN} characters")];
    }
    let expanded = rules::expand(statement);
    let own = match compile(&expanded) {
        Ok(own) => own,
        Err(error) => return vec![format!("the \"statement\" of \"sort_statements\" is not a valid regular expression: {error}")],
    };
    let mut out = vec![];
    if rules::fail_on_repeated_group(&chars(&expanded)) {
        out.push("the \"statement\" of \"sort_statements\" repeats a group that itself repeats (like (a+)+), which can run for ever: write it without".into());
    }
    if own.match_at(&[], 0).is_some() {
        out.push("the \"statement\" of \"sort_statements\" matches the empty text".into());
    }
    let asked = spec.get("by").and_then(Json::as_array).unwrap_or(&[]).iter().flat_map(|key| [key.get("group"), key.get("of")]).filter_map(|name| name.and_then(Json::as_str));
    for name in asked.chain(spec.get("writes").and_then(Json::as_str)) {
        if !own.names.contains_key(name) {
            out.push(format!("\"sort_statements\" names {name}, which its \"statement\" has no group for"));
        }
    }
    for name in template_names(&chars(spec.get("write").and_then(Json::as_str).unwrap_or(""))) {
        if !own.names.contains_key(&name) {
            out.push(format!("the \"write\" of \"sort_statements\" names {{{name}}}, which its \"statement\" has no group for"));
        }
    }
    if site.get("in").and_then(Json::as_str).is_some_and(|place| place != "body") || matches!(site.get("literals"), Some(Json::Bool(true))) {
        out.push("\"sort_statements\" is for a site in the body, without \"literals\"".into());
    }
    let group = spec.get("group").and_then(Json::as_str).unwrap_or("");
    if site.get("substitute").and_then(Json::as_array).unwrap_or(&[]).iter().any(|entry| entry.get("group").and_then(Json::as_str) == Some(group)) {
        out.push(format!("\"sort_statements\" writes the group {group} itself: a \"substitute\" cannot rewrite it too"));
    }
    out
}

/// The `"values"` of an `only_holds` guard: a list of whole numbers, as they are written in C.
fn held_values(spec: &Json) -> Option<Vec<String>> {
    let values = spec.get("values")?.as_array()?;
    let written: Vec<String> = values.iter().filter_map(|v| match v { Json::Int(n) if *n >= 0 => Some(n.to_string()), _ => None }).collect();
    (!written.is_empty() && written.len() == values.len()).then_some(written)
}

/// The names a site asks of earlier ones, in `match` (`@SAME:name@`) and `replace` (`{same:name}`).
fn same_names(site: &Json) -> Vec<String> {
    let mut out = vec![];
    for (key, slot) in [("match", rules::SAME_MATCH), ("replace", rules::SAME_TEXT)] {
        let text = chars(site.get(key).and_then(Json::as_str).unwrap_or(""));
        for m in crate::modules::pattern_repairs::re(slot).find_all(&text) {
            out.push(text[m[2].unwrap()..m[3].unwrap()].iter().collect());
        }
    }
    for entry in site.get("substitute").and_then(Json::as_array).unwrap_or(&[]) {
        for (key, slot) in [("match", rules::SAME_MATCH), ("replace", rules::SAME_TEXT)] {
            let text = chars(entry.get(key).and_then(Json::as_str).unwrap_or(""));
            for m in crate::modules::pattern_repairs::re(slot).find_all(&text) {
                out.push(text[m[2].unwrap()..m[3].unwrap()].iter().collect());
            }
        }
    }
    // the guards that read it: a regex on the listing or the body, and arithmetic
    for guard in site.get("where").and_then(Json::as_array).unwrap_or(&[]) {
        let body = |key: &str| guard.get(key).and_then(|g| g.get("has").or_else(|| g.get("lacks")));
        for value in [guard.get("asm_matches"), guard.get("number_holds"), guard.get("holds"), body("body_before"), body("body_through"), body("body_around")] {
            let text = chars(value.and_then(Json::as_str).unwrap_or(""));
            for m in crate::modules::pattern_repairs::re(rules::SAME_TEXT).find_all(&text) {
                out.push(text[m[2].unwrap()..m[3].unwrap()].iter().collect());
            }
        }
    }
    out
}

fn same_problems(site: &Json, earlier: &BTreeSet<String>) -> Vec<String> {
    same_names(site)
        .into_iter()
        .filter(|name| !earlier.contains(name))
        .map(|name| format!("{name} is asked of an earlier site, and no earlier \"match\" has a group of that name"))
        .collect()
}

/// The `"plus"` of a `group_compares`: a whole number, zero or more.
fn step(value: &Json) -> Option<u64> {
    match value {
        Json::Int(n) => u64::try_from(*n).ok(),
        _ => None,
    }
}

/// A group name Python would put in a set: lists and objects cannot be (`TypeError`, so `None`).
fn hashable(v: &Json) -> bool {
    !matches!(v, Json::Array(_) | Json::Object(_))
}

fn group_known(v: &Json, compiled: &Regex) -> bool {
    v.as_str().map_or(false, |g| compiled.names.contains_key(g))
}

/// `"nearest": regex`: what `asm_matches` asks of its pattern, asked of one on the body. Also the named groups it adds to
/// the site's, which must be new.
fn nearest_problems(spec: &Json, compiled: &Regex) -> (Vec<String>, Vec<String>) {
    let expanded = spec.as_str().map(|p| Json::Str(rules::expand(p)));
    let mut out: Vec<String> = asm_matches_problems(expanded.as_ref().unwrap_or(spec), compiled)
        .into_iter()
        .map(|p| p.replace("asm_matches", "nearest").replace("the target's assembly", "the function's body before the site"))
        .collect();
    if !out.is_empty() {
        return (out, vec![]);
    }
    let filled = rules::fill_asm_slots(&chars(&rules::expand(spec.as_str().unwrap_or(""))), |_| vec!['x']);
    let Ok(p) = Regex::new(&filled, MULTILINE) else { return (vec!["\"nearest\" is not a valid regular expression".into()], vec![]) };
    let mut lent: Vec<String> = p.names.keys().cloned().collect();
    lent.sort();
    for name in lent.iter().filter(|name| compiled.names.contains_key(*name)) {
        out.push(format!("\"nearest\" captures {{{name}}}, which \"match\" already has a group for"));
    }
    (out, lent)
}

fn guard_problems(guard: &Json, compiled: &Regex) -> Option<Vec<String>> {
    let k = keys(guard);
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["macro_free_context"]) {
        return Some(if matches!(guard.get("macro_free_context"), Some(Json::Bool(true))) { vec![] } else { vec!["\"macro_free_context\" is true".into()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["group_equals_any"]) {
        let spec = guard.get("group_equals_any").unwrap();
        let bad = || Some(vec!["\"group_equals_any\" is {\"group\": g, \"of\": [g, ...]} with groups the pattern has".to_string()]);
        if !matches!(spec, Json::Object(_)) || keys(spec) != BTreeSet::from(["group", "of"]) {
            return bad();
        }
        let (group, Some(Json::Array(of))) = (spec.get("group").unwrap(), spec.get("of")) else { return bad() };
        if !hashable(group) || !of.iter().all(hashable) {
            return None;
        }
        return if group_known(group, compiled) && of.iter().all(|g| group_known(g, compiled)) { Some(vec![]) } else { bad() };
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["group_differs"]) {
        let spec = guard.get("group_differs").unwrap();
        let bad = || Some(vec!["\"group_differs\" is {\"group\": g, \"from\": [g, ...]} with groups the pattern has".to_string()]);
        if !matches!(spec, Json::Object(_)) || keys(spec) != BTreeSet::from(["from", "group"]) {
            return bad();
        }
        let (group, Some(Json::Array(from))) = (spec.get("group").unwrap(), spec.get("from")) else { return bad() };
        if !hashable(group) || !from.iter().all(hashable) {
            return None;
        }
        return if !from.is_empty() && group_known(group, compiled) && from.iter().all(|g| group_known(g, compiled)) { Some(vec![]) } else { bad() };
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["declared_type"]) {
        let spec = guard.get("declared_type").unwrap();
        let bad = || Some(vec!["\"declared_type\" is {\"group\": g, \"kind\": \"integer\", \"int64\" or \"byte_array\"} with a group the pattern has".to_string()]);
        if !matches!(spec, Json::Object(_)) || keys(spec) != BTreeSet::from(["group", "kind"]) {
            return bad();
        }
        let group = spec.get("group").unwrap();
        if !hashable(group) {
            return None;
        }
        return if group_known(group, compiled) && matches!(spec.get("kind").and_then(Json::as_str), Some("integer" | "int64" | "byte_array")) { Some(vec![]) } else { bad() };
    }
    if matches!(guard, Json::Object(_)) && (k == BTreeSet::from(["asm_matches", "per_call"]) || k == BTreeSet::from(["asm_matches", "per_call", "every_call"])) {
        let mut out = asm_matches_problems(guard.get("asm_matches").unwrap(), compiled);
        if !guard.get("per_call").is_some_and(|g| group_known(g, compiled)) || guard.get("every_call").is_some_and(|v| !matches!(v, Json::Bool(true))) {
            out.push("\"per_call\" names the group of \"match\" holding a called function, with \"every_call\": true when each of its calls must have a match".into());
        }
        return Some(out);
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["asm_matches"]) {
        return Some(asm_matches_problems(guard.get("asm_matches").unwrap(), compiled));
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["asm_matches", "unnamed_in_body"]) {
        let pattern = guard.get("asm_matches").unwrap();
        let mut out = asm_matches_problems(pattern, compiled);
        let group = guard.get("unnamed_in_body").and_then(Json::as_str).unwrap_or("");
        if group.is_empty() || !pattern.as_str().is_some_and(|p| p.contains(&format!("(?P<{group}>"))) {
            out.push("\"unnamed_in_body\" names a (?P<name>...) group of its \"asm_matches\" pattern".into());
        }
        return Some(out);
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["asm_matches", "symbol_at"]) {
        let pattern = guard.get("asm_matches").unwrap();
        let mut out = asm_matches_problems(pattern, compiled);
        let spec = guard.get("symbol_at").unwrap();
        let captured = |key: &str| {
            let group = spec.get(key).and_then(Json::as_str).unwrap_or("");
            !group.is_empty() && pattern.as_str().is_some_and(|p| p.contains(&format!("(?P<{group}>")))
        };
        let shape = matches!(spec, Json::Object(_)) && keys(spec) == BTreeSet::from(["base", "offset", "symbol"]);
        if !(shape && spec.get("symbol").is_some_and(|g| group_known(g, compiled)) && captured("base") && captured("offset")) {
            out.push("\"symbol_at\" is {\"symbol\": a group of \"match\", \"base\": g, \"offset\": g} with (?P<name>...) groups of \"asm_matches\"".into());
        }
        return Some(out);
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["inside_loop"]) {
        let fine = matches!(guard.get("inside_loop"), Some(Json::Bool(_)));
        return Some(if fine { vec![] } else { vec!["\"inside_loop\" is true (the site stands in the body of a `for`, `while` or `do`) or false (it stands in none)".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["only_assigned"]) {
        let group = guard.get("only_assigned").unwrap();
        if !hashable(group) {
            return None;
        }
        return Some(if group_known(group, compiled) { vec![] } else { vec!["\"only_assigned\" names a group of the pattern: a local nothing reads".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && (k == BTreeSet::from(["asm_matches", "holds"]) || k == BTreeSet::from(["asm_matches", "holds", "unnamed_in_body"])) {
        let pattern = guard.get("asm_matches").unwrap();
        let mut out = asm_matches_problems(pattern, compiled);
        let names = guard.get("holds").and_then(Json::as_str).and_then(|c| crate::int_expr::names(c, true));
        let known = |n: &String| compiled.names.contains_key(n.as_str()) || pattern.as_str().is_some_and(|p| p.contains(&format!("(?P<{n}>")));
        if !names.is_some_and(|names| names.iter().all(known)) {
            out.push("\"holds\" is a condition such as \"hex(symbol) == hex(base) + offset\" over groups of the site or of its \"asm_matches\" pattern".into());
        }
        if let Some(group) = guard.get("unnamed_in_body") {
            if !group.as_str().is_some_and(|g| pattern.as_str().is_some_and(|p| p.contains(&format!("(?P<{g}>")))) {
                out.push("\"unnamed_in_body\" names a (?P<name>...) group of its \"asm_matches\" pattern".into());
            }
        }
        return Some(out);
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["number_holds"]) {
        // the names are checked with the site's captures, after its guards
        let fine = guard.get("number_holds").and_then(Json::as_str).and_then(|c| crate::int_expr::names(c, true)).is_some();
        return Some(if fine { vec![] } else { vec!["\"number_holds\" is a condition such as \"k0 - j0 == step / 2 && end > k0\" over groups that capture numbers".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["float_product"]) {
        let spec = guard.get("float_product").unwrap();
        let fine = matches!(spec, Json::Object(_))
            && keys(spec) == BTreeSet::from(["group", "of"])
            && spec.get("group").is_some_and(|g| group_known(g, compiled))
            && spec.get("of").and_then(Json::as_array).is_some_and(|of| of.len() == 2 && of.iter().all(|g| group_known(g, compiled)));
        return Some(if fine { vec![] } else { vec!["\"float_product\" is {\"group\": g, \"of\": [a, b]} with groups of the pattern: the integer literal of g is the f32 product of the float literals of a and b".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["members_in_a_row"]) {
        let spec = guard.get("members_in_a_row").unwrap();
        let members = spec.get("members").and_then(Json::as_array).unwrap_or(&[]);
        let good = group_known(spec.get("base").unwrap_or(&Json::Null), compiled) && members.len() > 1 && members.iter().all(|m| group_known(m, compiled));
        return Some(if good { vec![] } else { vec!["\"members_in_a_row\" is {\"base\": g, \"members\": [g, g, ..]} with groups the pattern has, a record or a pointer to one and two or more of its members, and optionally \"as\": the name {type_of:..} reads their type under".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["nearest_keeps"]) {
        let group = guard.get("nearest_keeps").unwrap();
        return Some(if hashable(group) && group_known(group, compiled) { vec![] } else { vec!["\"nearest_keeps\" names a group of the pattern: its value may be set again after the \"nearest\" match".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["not_volatile"]) {
        let group = guard.get("not_volatile").unwrap();
        return Some(if hashable(group) && group_known(group, compiled) { vec![] } else { vec!["\"not_volatile\" names a group of the pattern: a variable nothing declares volatile".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["called_unprototyped"]) {
        let group = guard.get("called_unprototyped").unwrap();
        return Some(if group_known(group, compiled) { vec![] } else { vec!["\"called_unprototyped\" names a group of the pattern: a member function pointer declared with no parameter list".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["never_written_through"]) {
        let group = guard.get("never_written_through").unwrap();
        if !hashable(group) {
            return None;
        }
        return Some(if group_known(group, compiled) { vec![] } else { vec!["\"never_written_through\" names a group of the pattern: a pointer the body only reads through".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["never_read_after"]) {
        let group = guard.get("never_read_after").unwrap();
        if matches!(group, Json::Object(_)) {
            // {"group": g, "until": "return"}: only the path to the `return` that ends the site's block is looked at
            let good = keys(group) == BTreeSet::from(["group", "until"]) && group.get("group").is_some_and(|g| group_known(g, compiled)) && group.get("until").and_then(Json::as_str) == Some("return");
            return Some(if good { vec![] } else { vec!["\"never_read_after\" is a group of the pattern, or {\"group\": g, \"until\": \"return\"}: a local not read again before the `return` that ends the site's block".to_string()] });
        }
        if !hashable(group) {
            return None;
        }
        return Some(if group_known(group, compiled) { vec![] } else { vec!["\"never_read_after\" names a group of the pattern: a local not read again before its next assignment".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["set_before_next_read"]) {
        let group = guard.get("set_before_next_read").unwrap();
        if !hashable(group) {
            return None;
        }
        return Some(if group_known(group, compiled) { vec![] } else { vec!["\"set_before_next_read\" names a group of the pattern: a local assigned before it is read again, after the site and round the loops it stands in".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["group_compares"]) {
        let spec = guard.get("group_compares").unwrap();
        let fine = matches!(spec, Json::Object(_))
            && match spec.get("op").and_then(Json::as_str) {
                Some(">" | ">=") => keys(spec) == BTreeSet::from(["group", "op", "than"]),
                Some("==") => match spec.get("plus") {
                    Some(plus) => step(plus).is_some() && keys(spec) == BTreeSet::from(["group", "op", "than", "plus"]),
                    None => keys(spec) == BTreeSet::from(["group", "op", "than"]),
                },
                _ => false,
            }
            && ["group", "than"].iter().all(|k| group_known(spec.get(k).unwrap(), compiled));
        let bad = "\"group_compares\" is {\"group\": g, \"op\": \">\" or \">=\", \"than\": g} with groups that capture integer literals, or \"op\": \"==\" with an optional whole \"plus\": the first is the second plus that";
        return Some(if fine { vec![] } else { vec![bad.to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["only_holds"]) {
        let spec = guard.get("only_holds").unwrap();
        let good = matches!(spec, Json::Object(_))
            && keys(spec) == BTreeSet::from(["group", "values"])
            && spec.get("group").is_some_and(|g| group_known(g, compiled))
            && held_values(spec).is_some();
        return Some(if good { vec![] } else { vec!["\"only_holds\" is {\"group\": g, \"values\": [0, 1]} with a group the pattern has, naming a local, and the whole numbers it may hold".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["every_assignment"]) {
        let spec = guard.get("every_assignment").unwrap();
        let reads = spec.get("reads").and_then(Json::as_str).unwrap_or("");
        let shape = matches!(spec, Json::Object(_)) && keys(spec) == BTreeSet::from(["group", "reads"]) && group_known(spec.get("group").unwrap(), compiled) && !reads.is_empty() && reads.chars().count() <= MAX_PATTERN;
        if !shape {
            return Some(vec!["\"every_assignment\" is {\"group\": g, \"reads\": regex} with a group the pattern has, naming a local or a declaration's list of them: the value of every assignment of each reads, all of it, as the regex".to_string()]);
        }
        let expanded = rules::expand(reads);
        return Some(match compile(&expanded) {
            Err(error) => vec![format!("the \"reads\" of \"every_assignment\" is not a valid regular expression: {error}")],
            Ok(_) if rules::fail_on_repeated_group(&chars(&expanded)) => vec!["the \"reads\" of \"every_assignment\" repeats a group that itself repeats (like (a+)+), which can run for ever: write it without".to_string()],
            Ok(_) => vec![],
        });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["group_lacks"]) {
        let spec = guard.get("group_lacks").unwrap();
        let fine = matches!(spec, Json::Object(_))
            && keys(spec) == BTreeSet::from(["group", "word"])
            && group_known(spec.get("group").unwrap(), compiled)
            && spec.get("word").and_then(Json::as_str).is_some_and(|w| {
                let named = w.strip_prefix('{').and_then(|w| w.strip_suffix('}'));
                match named {
                    Some(other) => compiled.names.contains_key(other),
                    None => !w.is_empty() && w.chars().all(|c| c.is_alphanumeric() || c == '_'),
                }
            });
        let bad = "\"group_lacks\" is {\"group\": g, \"word\": w} with a group the pattern has and one word, or {other} for the text another group captured";
        return Some(if fine { vec![] } else { vec![bad.to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["declared_as"]) {
        let spec = guard.get("declared_as").unwrap();
        let pattern = spec.get("type").and_then(Json::as_str).filter(|p| !p.is_empty() && p.chars().count() <= MAX_PATTERN);
        let good = matches!(spec, Json::Object(_))
            && keys(spec) == BTreeSet::from(["group", "type"])
            && spec.get("group").is_some_and(|g| group_known(g, compiled))
            && pattern.is_some_and(|p| compile(p).is_ok() && !rules::fail_on_repeated_group(&chars(p)));
        return Some(if good { vec![] } else { vec!["\"declared_as\" is {\"group\": g, \"type\": regex} with a group the pattern has: the declaration with its name taken out, as `f32 \\[3\\]` or `u8 \\*`".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["member_declared_as"]) {
        let spec = guard.get("member_declared_as").unwrap();
        let pattern = spec.get("type").and_then(Json::as_str);
        let good = matches!(spec, Json::Object(_))
            && keys(spec) == BTreeSet::from(["base", "member", "type"])
            && ["base", "member"].iter().all(|p| spec.get(p).is_some_and(|g| group_known(g, compiled)))
            && pattern.is_some_and(|p| compile(p).is_ok() && !rules::fail_on_repeated_group(&chars(p)));
        return Some(if good { vec![] } else { vec!["\"member_declared_as\" is {\"base\": g, \"member\": g, \"type\": regex} with groups the pattern has: a record or a pointer to one, its member, and the member's declaration with its name taken out, as `u8 \\[4\\]`".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["offset_of_member"]) {
        let spec = guard.get("offset_of_member").unwrap();
        let mut parts = BTreeSet::from(["as", "base", "member"]);
        for optional in ["element", "stride_as", "type"] {
            if spec.get(optional).is_some() {
                parts.insert(optional);
            }
        }
        // (`stride_as` is a second new name, and only an element has a stride)
        let stride = spec.get("stride_as").is_none_or(|s| {
            spec.get("element").is_some() && s.as_str().is_some_and(|n| Some(n) != spec.get("as").and_then(Json::as_str) && compile(&format!("(?P<{n}>.)")).is_ok() && !compiled.names.contains_key(n))
        });
        // the name is one a template's `{=...}` can say, and no group of the pattern: that one would hide it
        let name = spec.get("as").and_then(Json::as_str).is_some_and(|n| compile(&format!("(?P<{n}>.)")).is_ok() && !compiled.names.contains_key(n));
        let good = matches!(spec, Json::Object(_))
            && keys(spec) == parts
            && ["base", "member"].iter().all(|p| spec.get(p).is_some_and(|g| group_known(g, compiled)))
            && name
            && stride
            && spec.get("element").is_none_or(|g| group_known(g, compiled))
            && spec.get("type").is_none_or(|t| t.as_str().is_some_and(|p| !p.is_empty() && p.chars().count() <= MAX_PATTERN && compile(p).is_ok() && !rules::fail_on_repeated_group(&chars(p))));
        return Some(if good { vec![] } else { vec!["\"offset_of_member\" is {\"base\": g, \"member\": g, \"as\": name} with groups the pattern has: a record, a pointer to one or an array of them, and its member, whose offset in bytes is lent as the number `name` (a new name) for {=...}; optionally \"type\": regex, the member's declaration with its name taken out, as `u8 \\[4\\]`; for a member of an array of records, \"element\": g naming a member of one element (lent: where it starts in element 0) and \"stride_as\": name for the element's size".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["helper_parameter"]) {
        let spec = guard.get("helper_parameter").unwrap();
        let good = matches!(spec, Json::Object(_))
            && keys(spec) == BTreeSet::from(["group", "type"])
            && spec.get("group").is_some_and(|g| group_known(g, compiled))
            && spec.get("type").and_then(Json::as_str).is_some_and(|p| !p.is_empty() && p.chars().count() <= MAX_PATTERN && compile(p).is_ok() && !rules::fail_on_repeated_group(&chars(p)));
        return Some(if good { vec![] } else { vec!["\"helper_parameter\" is {\"group\": g, \"type\": regex} with a group the pattern has: a parameter of the helper the site is in, whose type reads like this and which its body names nowhere outside the site".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["same_at_reads"]) {
        let spec = guard.get("same_at_reads").unwrap();
        let good = matches!(spec, Json::Object(_))
            && keys(spec) == BTreeSet::from(["local", "value"])
            && ["local", "value"].iter().all(|p| spec.get(p).is_some_and(|g| group_known(g, compiled)));
        return Some(if good { vec![] } else { vec!["\"same_at_reads\" is {\"local\": g, \"value\": g} with groups the pattern has: a local and the value it is assigned, which reads the same at every later read of the local".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["size_of"]) {
        let spec = guard.get("size_of").unwrap();
        // (a new name, as for `offset_of_member`)
        let name = spec.get("as").and_then(Json::as_str).is_some_and(|n| compile(&format!("(?P<{n}>.)")).is_ok() && !compiled.names.contains_key(n));
        let good = matches!(spec, Json::Object(_))
            && keys(spec) == BTreeSet::from(["as", "group"])
            && spec.get("group").is_some_and(|g| group_known(g, compiled))
            && name;
        return Some(if good { vec![] } else { vec!["\"size_of\" is {\"group\": g, \"as\": name} with a group the pattern has that names a variable: the bytes of the record or scalar it is, points at or is an array of are lent as the number `name` (a new name) for {=...}".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["helper_like"]) {
        let spec = guard.get("helper_like").unwrap();
        let pattern = spec.get("definition").and_then(Json::as_str).filter(|p| !p.is_empty() && p.chars().count() <= MAX_PATTERN);
        let good = matches!(spec, Json::Object(_))
            && keys(spec) == BTreeSet::from(["definition", "group"])
            && spec.get("group").is_some_and(|g| group_known(g, compiled))
            && pattern.is_some_and(|p| compile(p).is_ok() && !rules::fail_on_repeated_group(&chars(p)));
        return Some(if good { vec![] } else { vec!["\"helper_like\" is {\"group\": g, \"definition\": regex} with a group the pattern has: a `static` or `inline` function of the file, and its parameter list and body on one line, as `\\(s32 (?P<a>\\w+)\\) \\{ return (?P=a); \\}`".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["derives_from"]) {
        let spec = guard.get("derives_from").unwrap();
        let pattern = spec.get("base").and_then(Json::as_str).filter(|p| !p.is_empty() && p.chars().count() <= MAX_PATTERN);
        let good = matches!(spec, Json::Object(_))
            && keys(spec) == BTreeSet::from(["base", "group"])
            && spec.get("group").is_some_and(|g| group_known(g, compiled))
            && pattern.is_some_and(|p| compile(p).is_ok() && !rules::fail_on_repeated_group(&chars(p)));
        return Some(if good { vec![] } else { vec!["\"derives_from\" is {\"group\": g, \"base\": regex} with a group the pattern has: a C++ class, and its first base's name".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["member_at"]) {
        // the names of "offset" are checked with the site's captures, after its guards
        let spec = guard.get("member_at").unwrap();
        let mut parts = BTreeSet::from(["as", "base", "offset"]);
        if spec.get("type").is_some() {
            parts.insert("type");
        }
        if spec.get("inner") == Some(&Json::Bool(true)) {
            parts.insert("inner");
        }
        let name = spec.get("as").and_then(Json::as_str).is_some_and(|n| compile(&format!("(?P<{n}>.)")).is_ok());
        let good = matches!(spec, Json::Object(_))
            && keys(spec) == parts
            && spec.get("base").is_some_and(|g| group_known(g, compiled))
            && spec.get("offset").and_then(Json::as_str).and_then(|e| crate::int_expr::names(e, false)).is_some()
            && name
            && spec.get("type").is_none_or(|t| t.as_str().is_some_and(|p| !p.is_empty() && p.chars().count() <= MAX_PATTERN && compile(p).is_ok() && !rules::fail_on_repeated_group(&chars(p))));
        return Some(if good { vec![] } else { vec!["\"member_at\" is {\"base\": g, \"offset\": expression, \"as\": name} with a group the pattern has: a record, a pointer to one or an array of them, the bytes into it, as `hex(sym) - hex(table)`, and the name its member there is written under as {type_of:name}; optionally \"type\": regex, how the member's own type reads, and \"inner\": true, to follow the offset into a member that is a record (`pos.x`)".to_string()] });
    }
    if matches!(guard, Json::Object(_)) && k == BTreeSet::from(["member_offset"]) {
        let spec = guard.get("member_offset").unwrap();
        let mut parts = BTreeSet::from(["from", "member", "offset", "record"]);
        if spec.get("type").is_some() {
            parts.insert("type");
        }
        let good = matches!(spec, Json::Object(_)) && keys(spec) == parts && parts.iter().all(|p| spec.get(p).is_some_and(|g| group_known(g, compiled)));
        return Some(if good { vec![] } else { vec!["\"member_offset\" is {\"record\": g, \"member\": g, \"from\": g, \"offset\": g} with groups the pattern has: a record type, its member and two integer literals, and optionally \"type\": g, the type of the read".to_string()] });
    }
    for key in ["body_before", "body_through", "body_around"] {
        if matches!(guard, Json::Object(_)) && k == BTreeSet::from([key]) {
            let spec = guard.get(key).unwrap();
            let pattern = match keys(spec).into_iter().collect::<Vec<_>>()[..] {
                [side @ ("has" | "lacks")] => spec.get(side),
                _ => return Some(vec![format!("\"{key}\" is {{\"has\": regex}} or {{\"lacks\": regex}} on the function's body, with {{group}} for the text of a group the pattern has")]),
            };
            return Some(asm_matches_problems(pattern.unwrap(), compiled).into_iter().map(|p| p.replace("asm_matches", key).replace("the target's assembly", "the function's body")).collect());
        }
    }
    Some(vec![format!("unknown guard {}: one of group_equals_any, group_differs, declared_type, declared_as, asm_matches, never_written_through, never_read_after, body_before, body_through, member_offset, member_at, member_declared_as, helper_like, derives_from, group_compares, group_lacks, only_assigned, every_assignment, only_holds, number_holds, inside_loop, float_product, called_unprototyped, members_in_a_row, helper_parameter, same_at_reads, not_volatile, nearest_keeps", guard.repr())])
}

/// `{"asm_matches": regex}`: the target's assembly has code that matches, where `{group}` is that group's text of the site.
fn asm_matches_problems(spec: &Json, compiled: &Regex) -> Vec<String> {
    let Some(pattern) = spec.as_str().filter(|p| !p.is_empty()) else {
        return vec!["\"asm_matches\" is a regex on the target's assembly, with {group} for the text of a group the pattern has".into()];
    };
    let text = chars(pattern);
    if text.len() > MAX_PATTERN {
        return vec![format!("\"asm_matches\" is longer than {MAX_PATTERN} characters")];
    }
    let mut out: Vec<String> = rules::asm_slots(&text)
        .into_iter()
        .filter(|name| !compiled.names.contains_key(name))
        .map(|name| format!("\"asm_matches\" names {{{name}}}, which \"match\" has no group for"))
        .collect();
    // `{same:name}` is an earlier site's text, taken literally when the rule runs
    let same = crate::modules::pattern_repairs::re(rules::SAME_TEXT);
    let mut unsame: Vec<char> = vec![];
    let mut at = 0;
    for m in same.find_all(&text) {
        unsame.extend_from_slice(&text[at..m[0].unwrap()]);
        unsame.push('x');
        at = m[1].unwrap();
    }
    unsame.extend_from_slice(&text[at..]);
    let filled = rules::fill_asm_slots(&rules::numbers_as_ones(&unsame), |_| vec!['x']);
    match Regex::new(&filled, MULTILINE) {
        Err(error) => out.push(format!("\"asm_matches\" is not a valid regular expression: {error}")),
        Ok(_) if rules::fail_on_repeated_group(&filled) => {
            out.push("\"asm_matches\" repeats a group that itself repeats (like (a+)+), which can run for ever: write it without".into())
        }
        Ok(p) if p.match_at(&[], 0).is_some() => out.push("\"asm_matches\" matches the empty text".into()),
        Ok(_) => {}
    }
    out
}

fn prepend_problems(prepend: &Json) -> Vec<String> {
    let (Some(Json::Str(pattern)), Some(Json::Str(_))) = (prepend.get("pattern"), prepend.get("text")) else {
        return vec![PREPEND_SHAPE.into()];
    };
    if keys(prepend) != BTreeSet::from(["pattern", "text"]) {
        return vec![PREPEND_SHAPE.into()];
    }
    if let Err(error) = compile(pattern) {
        return vec![format!("\"prepend_unless_declared\" pattern is not a valid regular expression: {error}")];
    }
    let chars: Vec<char> = pattern.chars().collect();
    if chars.len() > MAX_PATTERN || rules::fail_on_repeated_group(&chars) {
        return vec!["\"prepend_unless_declared\" pattern is too long or repeats a repeated group".into()];
    }
    vec![]
}

const PREPEND_SHAPE: &str = "\"prepend_unless_declared\" is {\"pattern\": regex, \"text\": the text to put before the function}";

fn children_problems(children: Option<&Json>, families: &[&str]) -> Vec<String> {
    let shape = vec!["\"children\" is {\"all\": family, \"each\": {...}}".to_string()];
    let Some(children @ Json::Object(members)) = children else { return shape };
    if members.is_empty() || !keys(children).is_subset(&BTreeSet::from(["all", "cross", "each", "nested", "require_all_sites"])) {
        return shape;
    }
    let mut out = vec![];
    if let Some(nested) = children.get("nested") {
        let passes = nested.get("passes").and_then(|m| if let Json::Int(m) = m { Some(*m) } else { None });
        let ok = matches!(nested, Json::Object(_))
            && keys(nested) == BTreeSet::from(["family", "passes"])
            && nested.get("family").and_then(Json::as_str).is_some_and(|s| families.contains(&s))
            && passes.is_some_and(|m| (2..=MAX_PASSES as i64).contains(&m));
        if !ok || children.get("all").is_none() {
            out.push(format!("\"children.nested\" is {{\"family\": one of \"families\", \"passes\": 2 to {MAX_PASSES}}}, beside \"children.all\": that child with the rule run on it again, for sites that stand inside one another"));
        }
    }
    if children.get("require_all_sites").is_some_and(|v| !matches!(v, Json::Bool(_))) {
        out.push("\"children.require_all_sites\" is true or false".into());
    }
    let in_families = |v: Option<&Json>| v.and_then(Json::as_str).map_or(false, |s| families.contains(&s));
    if let Some(all) = children.get("all") {
        if !in_families(Some(all)) {
            out.push("\"children.all\" must be one of \"families\"".into());
        }
    }
    let mut crossed = 0;
    if let Some(cross) = children.get("cross") {
        let most = cross.get("max").and_then(|m| if let Json::Int(m) = m { Some(*m) } else { None });
        let ok = matches!(cross, Json::Object(_)) && keys(cross) == BTreeSet::from(["family", "max"]) && in_families(cross.get("family"));
        match most.filter(|m| ok && (1..=MAX_CHILDREN as i64).contains(m)) {
            Some(m) => crossed = m,
            None => out.push(format!("\"children.cross\" is {{\"family\": one of \"families\", \"max\": 1 to {MAX_CHILDREN}}}: one child for each choice of one edit of every site")),
        }
        if crossed + children.get("all").is_some() as i64 > MAX_CHILDREN as i64 {
            out.push(format!("a rule makes at most {MAX_CHILDREN} children"));
        }
    }
    match children.get("each") {
        None | Some(Json::Null) => {}
        Some(each) => {
            let ok_shape = matches!(each, Json::Object(_))
                && keys(each).is_subset(&BTreeSet::from(["family", "when_sites_over", "max"]))
                && in_families(each.get("family"));
            if !ok_shape {
                out.push("\"children.each\" is {\"family\": one of \"families\", \"when_sites_over\": n, \"max\": n}".into());
            } else {
                let over = each.get("when_sites_over").unwrap_or(&Json::Int(0));
                let most = each.get("max").cloned().unwrap_or(Json::Int(MAX_EACH as i64));
                let non_negative = |n: &Json| match n {
                    Json::Int(v) => *v >= 0,
                    Json::Big(s) => !s.starts_with('-'),
                    _ => false,
                };
                let most_in_range = matches!(most, Json::Int(m) if (1..=MAX_EACH as i64).contains(&m));
                if !non_negative(over) || !non_negative(&most) || !most_in_range {
                    out.push(format!("\"when_sites_over\" must be a count and \"max\" between 1 and {MAX_EACH}"));
                } else if let Json::Int(m) = most {
                    if children.get("all").is_some() as i64 + m + crossed > MAX_CHILDREN as i64 {
                        out.push(format!("a rule makes at most {MAX_CHILDREN} children"));
                    }
                }
            }
        }
    }
    out
}

/// A validated rule, its patterns still as text (the engine compiles them; `compile_rule` has checked that they compile).
#[derive(Clone, Debug)]
pub struct Rule {
    pub id: String,
    pub description: String,
    pub families: Vec<String>,
    pub archs: Vec<String>,
    pub lanes: Vec<String>,
    pub order: i128,
    /// The context `run` reads, in the registry's names: `source`, `name`, then `asm` when there is a gate or an `asm_matches` guard and `header` when
    /// there is a prototype to prepend.
    pub needs: Vec<String>,
    pub spec: RuleSpec,
    /// `children.nested`: (family, passes). The `all` child with the rule run on it again, up to `passes` runs in all.
    pub nested: Option<(String, usize)>,
    /// The file it came from.
    pub path: String,
}

impl Rule {
    /// `rule:<id>`, the registry name.
    pub fn module(&self) -> String {
        format!("{PREFIX}{}", self.id)
    }

    /// `[(family, source)]` for one function: what `variants` of a module returns.
    pub fn apply(&self, source: &str, name: &str, asm: &str, header: &str) -> Vec<(String, String)> {
        self.apply_with_context(source, name, asm, Some(header), None, None)
    }

    /// Complete explicit preprocessing inputs; missing facts cannot satisfy `macro_free_context`.
    pub fn apply_with_context(&self, source: &str, name: &str, asm: &str, header: Option<&str>, flags: Option<&str>, preprocessing: Option<&str>) -> Vec<(String, String)> {
        let c = |s: &str| s.chars().collect::<Vec<char>>();
        let header = header.map(c);
        let once = |source: &str| -> Vec<(String, String)> {
            rules::apply_with_context(&self.spec, &c(source), &c(name), &c(asm), header.as_deref(), flags, preprocessing)
                .unwrap_or_default()
                .into_iter()
                .map(|(family, text)| (family, text.into_iter().collect()))
                .collect()
        };
        let mut out = once(source);
        // `children.nested`: a site never takes text an earlier one took, so a site inside another's text (a loop in a
        // loop the rule rewrote) waits for the next run. One more child holds every run's edits, when a later run added any.
        if let Some((family, passes)) = &self.nested {
            let all: String = self.spec.all_family.iter().collect();
            let whole = |made: Vec<(String, String)>| made.into_iter().find(|child| child.0 == all).map(|child| child.1);
            if let Some(mut child) = whole(out.clone()) {
                let mut deeper = false;
                for _ in 1..*passes {
                    match whole(once(&child)) {
                        Some(next) if next != child => {
                            child = next;
                            deeper = true;
                        }
                        _ => break,
                    }
                }
                if deeper {
                    out.push((family.clone(), child));
                }
            }
        }
        // A rule may not take from a call an argument the target may pass it: such a child is one instruction closer and
        // calls its callee wrongly. Every rule is held to it, as the modules that drop arguments are (#8713).
        // Nor may it give a call an argument the target never sets (`call_slots::gains_fit`).
        out.retain(|(_, child)| call_slots::keeps(&c(source), &c(child), &c(name), &c(asm)) && call_slots::gains_fit(&c(source), &c(child), &c(name), &c(asm)));
        out
    }
}

fn texts(list: &Json) -> Vec<String> {
    list.as_array().unwrap_or(&[]).iter().filter_map(|s| s.as_str().map(str::to_string)).collect()
}

fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

/// A count the way `_asm_has` compares it (`item.get('argc', len(args)) == len(args)`): a value that equals no operand
/// count (a string, a negative number) is one nothing matches.
fn argc_of(v: &Json) -> usize {
    match v {
        Json::Int(n) if *n >= 0 => *n as usize,
        Json::Bool(b) => *b as usize,
        Json::Float(f) if *f >= 0.0 && f.fract() == 0.0 && *f < 1e9 => *f as usize,
        _ => usize::MAX,
    }
}

fn asm_item(item: &Json) -> AsmItem {
    match item {
        Json::Str(s) => AsmItem { ops: vec![chars(s)], argc: None, args: [None, None, None, None] },
        _ => {
            let ops = match item.get("op") {
                Some(Json::Array(list)) => list.iter().filter_map(Json::as_str).map(chars).collect(),
                Some(Json::Str(s)) => vec![chars(s)],
                _ => vec![],
            };
            // an operand that is not text equals no operand text; an operand never contains a newline
            let arg = |k: usize| item.get(OPERANDS[k]).map(|v| v.as_str().map_or(vec!['\n'], chars));
            AsmItem { ops, argc: item.get("argc").map(argc_of), args: [arg(0), arg(1), arg(2), arg(3)] }
        }
    }
}

fn count(v: Option<&Json>, default: usize) -> usize {
    match v {
        Some(Json::Int(n)) => *n as usize,
        Some(Json::Big(_)) => usize::MAX,
        _ => default,
    }
}

/// The `Rule` for a parsed JSON value, or the sentences that list what is wrong, joined with `; ` as Python's `ValueError`.
pub fn compile_rule(rule: &Json, path: &str) -> Result<Rule, String> {
    let found = problems(rule);
    if !found.is_empty() {
        return Err(found.join("; "));
    }
    let sites = rule.get("sites").and_then(Json::as_array).unwrap_or(&[]);
    let spec_sites: Vec<SiteSpec> = sites
        .iter()
        .map(|site| SiteSpec {
            pattern: site.get("match").and_then(Json::as_str).unwrap_or("").to_string(),
            place: site.get("in").and_then(Json::as_str).and_then(Place::named).unwrap_or(Place::Body),
            guards: site
                .get("where")
                .and_then(Json::as_array)
                .unwrap_or(&[])
                .iter()
                .map(|g| {
                    if let Some(pattern) = g.get("asm_matches").and_then(Json::as_str) {
                        let unnamed = g.get("unnamed_in_body").and_then(Json::as_str).map(str::to_string);
                        let symbol_at = g.get("symbol_at").map(|s| {
                            let name = |key: &str| s.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                            (name("symbol"), name("base"), name("offset"))
                        });
                        let holds = g.get("holds").and_then(Json::as_str).map(str::to_string);
                        let per_call = g.get("per_call").and_then(Json::as_str).map(str::to_string);
                        let every_call = g.get("every_call").is_some();
                        return Guard { asm: Some(pattern.to_string()), unnamed, symbol_at, holds, per_call, every_call, ..Guard::default() };
                    }
                    if let Some(condition) = g.get("number_holds").and_then(Json::as_str) {
                        return Guard { number: Some(condition.to_string()), ..Guard::default() };
                    }
                    if let Some(spec) = g.get("float_product") {
                        let group = spec.get("group").and_then(Json::as_str).unwrap_or("").to_string();
                        return Guard { group, others: texts(spec.get("of").unwrap_or(&Json::Null)), product: true, ..Guard::default() };
                    }
                    if let Some(spec) = g.get("members_in_a_row") {
                        let text = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                        let row = rules::MembersInARow { base: text("base"), members: texts(spec.get("members").unwrap_or(&Json::Null)), name: spec.get("as").and_then(Json::as_str).map(str::to_string) };
                        return Guard { row: Some(row), ..Guard::default() };
                    }
                    if let Some(group) = g.get("nearest_keeps").and_then(Json::as_str) {
                        return Guard { group: group.to_string(), keeps: true, ..Guard::default() };
                    }
                    if let Some(group) = g.get("not_volatile").and_then(Json::as_str) {
                        return Guard { group: group.to_string(), not_volatile: true, ..Guard::default() };
                    }
                    if let Some(group) = g.get("called_unprototyped").and_then(Json::as_str) {
                        return Guard { group: group.to_string(), unprototyped: true, ..Guard::default() };
                    }
                    if let Some(group) = g.get("never_written_through").and_then(Json::as_str) {
                        return Guard { group: group.to_string(), kept: true, ..Guard::default() };
                    }
                    if let Some(spec) = g.get("never_read_after").filter(|spec| matches!(spec, Json::Object(_))) {
                        let group = spec.get("group").and_then(Json::as_str).unwrap_or("").to_string();
                        return Guard { group, unread: true, until_return: true, ..Guard::default() };
                    }
                    if matches!(g.get("macro_free_context"), Some(Json::Bool(true))) {
                        return Guard { macro_free_context: true, ..Guard::default() };
                    }
                    if let Some(group) = g.get("never_read_after").and_then(Json::as_str) {
                        return Guard { group: group.to_string(), unread: true, ..Guard::default() };
                    }
                    if let Some(group) = g.get("set_before_next_read").and_then(Json::as_str) {
                        return Guard { group: group.to_string(), unread_round: true, ..Guard::default() };
                    }
                    if let Some(spec) = g.get("group_compares") {
                        let name = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                        let (compare, apart) = match name("op").as_str() {
                            "==" => (None, Some(spec.get("plus").and_then(step).unwrap_or(0))),
                            op => (Some(op == ">"), None),
                        };
                        return Guard { group: name("group"), others: vec![name("than")], compare, apart, ..Guard::default() };
                    }
                    if let Some(spec) = g.get("only_holds") {
                        let group = spec.get("group").and_then(Json::as_str).unwrap_or("").to_string();
                        return Guard { group, holds_only: held_values(spec), ..Guard::default() };
                    }
                    if let Some(spec) = g.get("every_assignment") {
                        let name = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                        return Guard { group: name("group"), assigned_like: Some(name("reads")), ..Guard::default() };
                    }
                    if let Some(spec) = g.get("group_lacks") {
                        let name = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                        return Guard { group: name("group"), lacks: Some(name("word")), ..Guard::default() };
                    }
                    if let Some(spec) = g.get("declared_as") {
                        let text = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                        return Guard { group: text("group"), declared: Some(text("type")), ..Guard::default() };
                    }
                    let around = g.get("body_around").is_some();
                    if let Some((spec, through)) = g.get("body_before").or(g.get("body_around")).map(|s| (s, false)).or_else(|| g.get("body_through").map(|s| (s, true))) {
                        let side = |key: &str| spec.get(key).and_then(Json::as_str).map(str::to_string);
                        let lacks = side("lacks").is_some();
                        let near = side("has").or_else(|| side("lacks")).map(|pattern| BodyGuard { pattern, through, around, lacks });
                        return Guard { near, ..Guard::default() };
                    }
                    if let Some(spec) = g.get("member_declared_as") {
                        let text = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                        return Guard { member_declared: Some((text("base"), text("member"), text("type"))), ..Guard::default() };
                    }
                    if let Some(spec) = g.get("offset_of_member") {
                        let text = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                        let given = |key: &str| spec.get(key).and_then(Json::as_str).map(str::to_string);
                        let offset_of = Some(rules::OffsetOf { base: text("base"), member: text("member"), name: text("as"), kind: given("type"), element: given("element"), stride: given("stride_as") });
                        return Guard { offset_of, ..Guard::default() };
                    }
                    if let Some(spec) = g.get("helper_parameter") {
                        let text = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                        return Guard { group: text("group"), spare_parameter: Some(text("type")), ..Guard::default() };
                    }
                    if let Some(spec) = g.get("same_at_reads") {
                        let text = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                        return Guard { group: text("local"), others: vec![text("value")], same_at_reads: true, ..Guard::default() };
                    }
                    if let Some(spec) = g.get("size_of") {
                        let text = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                        return Guard { size_of: Some((text("group"), text("as"))), ..Guard::default() };
                    }
                    if let Some(spec) = g.get("helper_like") {
                        let text = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                        return Guard { group: text("group"), helper: Some(text("definition")), ..Guard::default() };
                    }
                    if let Some(spec) = g.get("derives_from") {
                        let text = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                        return Guard { group: text("group"), derives: Some(text("base")), ..Guard::default() };
                    }
                    if let Some(spec) = g.get("member_offset") {
                        let text = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                        let member = Some(MemberOffset { record: text("record"), member: text("member"), from: text("from"), offset: text("offset"), kind: spec.get("type").and_then(Json::as_str).map(str::to_string) });
                        return Guard { member, ..Guard::default() };
                    }
                    if let Some(spec) = g.get("member_at") {
                        let text = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                        let member_at = Some(rules::MemberAt { base: text("base"), offset: text("offset"), name: text("as"), kind: spec.get("type").and_then(Json::as_str).map(str::to_string), inner: spec.get("inner").is_some() });
                        return Guard { member_at, ..Guard::default() };
                    }
                    if let Some(inside) = g.get("inside_loop") {
                        let looped = matches!(inside, Json::Bool(true));
                        return Guard { looped, unlooped: !looped, ..Guard::default() };
                    }
                    if let Some(group) = g.get("only_assigned").and_then(Json::as_str) {
                        return Guard { group: group.to_string(), assigned_only: true, ..Guard::default() };
                    }
                    let equals_any = g.get("group_equals_any").is_some();
                    let differs = g.get("group_differs").is_some();
                    let spec = g.get("group_equals_any").or_else(|| g.get("group_differs")).or_else(|| g.get("declared_type")).unwrap();
                    Guard {
                        equals_any,
                        differs,
                        group: spec.get("group").and_then(Json::as_str).unwrap_or("").to_string(),
                        // `declared_type` has no groups to compare with: a kind other than `integer` travels here
                        others: match spec.get("kind").and_then(Json::as_str) {
                            Some(kind @ ("int64" | "byte_array")) => vec![kind.to_string()],
                            _ => texts(spec.get("of").or_else(|| spec.get("from")).unwrap_or(&Json::Null)),
                        },
                        ..Guard::default()
                    }
                })
                .collect(),
            template: chars(site.get("replace").and_then(Json::as_str).unwrap_or("")),
            row_table: site.get("row_table").map(|rows| {
                let name = |key: &str| rows.get(key).and_then(Json::as_str).map(str::to_string);
                RowTable { table: name("table").unwrap_or_default(), row: name("row").unwrap_or_default(), element: name("element") }
            }),
            drop_unused: texts(site.get("drop_unused").unwrap_or(&Json::Null)),
            required: matches!(site.get("required"), Some(Json::Bool(true))),
            declare: site.get("declare").and_then(Json::as_str).map(chars),
            stage: site.get("stage_before_nearest").and_then(Json::as_str).map(chars),
            companion: matches!(site.get("companion"), Some(Json::Bool(true))),
            present: matches!(site.get("present"), Some(Json::Bool(true))),
            nearest: site.get("nearest").and_then(Json::as_str).map(str::to_string),
            spare_local: site.get("spare_local").map(|spec| {
                let name = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                (name("as"), if spec.get("like").is_some() { rules::Spare::Like(name("like")) } else { rules::Spare::Type(name("type")) })
            }),
            unset_local: site.get("unset_local").map(|spec| {
                let name = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                (name("as"), name("type"))
            }),
            must_vanish: texts(site.get("must_vanish").unwrap_or(&Json::Null)),
            inline_reads: site.get("inline_reads").map(|spec| {
                let name = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                (name("local"), name("value"))
            }),
            steady: site.get("inline_reads").is_some_and(|spec| matches!(spec.get("steady"), Some(Json::Bool(true)))),
            substitute: site
                .get("substitute")
                .and_then(Json::as_array)
                .unwrap_or(&[])
                .iter()
                .map(|entry| {
                    let text = |key: &str| entry.get(key).and_then(Json::as_str).unwrap_or("");
                    rules::Substitute {
                        reach: rules::Reach::region(text("region")).unwrap_or_else(|| rules::Reach::Group(text("group").to_string())),
                        pattern: text("match").to_string(),
                        template: chars(text("replace")),
                        optional: entry.get("optional").is_some(),
                    }
                })
                .collect(),
            literals: matches!(site.get("literals"), Some(Json::Bool(true))),
            declare_above: site.get("declare_above").and_then(Json::as_str).map(chars),
            sort: site.get("sort_statements").map(|spec| {
                let text = |key: &str| spec.get(key).and_then(Json::as_str).unwrap_or("").to_string();
                rules::SortStatements {
                    group: text("group"),
                    statement: text("statement"),
                    by: spec
                        .get("by")
                        .and_then(Json::as_array)
                        .unwrap_or(&[])
                        .iter()
                        .map(|key| {
                            let part = |name: &str| key.get(name).and_then(Json::as_str).unwrap_or("");
                            (part("group").to_string(), rules::SortOrder::named(part("order")).unwrap_or(rules::SortOrder::FirstSeen), key.get("of").and_then(Json::as_str).map(str::to_string))
                        })
                        .collect(),
                    writes: text("writes"),
                    template: spec.get("write").and_then(Json::as_str).map(chars),
                }
            }),
        })
        .collect();
    let gate: Vec<Vec<AsmItem>> = rule
        .get("gate")
        .and_then(Json::as_array)
        .unwrap_or(&[])
        .iter()
        .filter_map(|entry| entry.get("asm_has").and_then(Json::as_array))
        .map(|items| items.iter().map(asm_item).collect())
        .collect();
    let prepend = match rule.get("prepend_unless_declared") {
        Some(p @ Json::Object(_)) => Some((
            chars(p.get("pattern").and_then(Json::as_str).unwrap_or("")),
            chars(p.get("text").and_then(Json::as_str).unwrap_or("")),
        )),
        _ => None,
    };
    let children = rule.get("children").unwrap();
    let each = match children.get("each") {
        Some(e @ Json::Object(_)) => Some((
            chars(e.get("family").and_then(Json::as_str).unwrap_or("")),
            count(e.get("when_sites_over"), 0),
            count(e.get("max"), MAX_EACH),
        )),
        _ => None,
    };
    // `children.nested`: the sites stand inside one another, so each lets the matches inside an untaken one be tried
    let mut spec_sites = spec_sites;
    if rule.get("children").is_some_and(|c| c.get("nested").is_some()) {
        for site in &mut spec_sites {
            site.guards.push(Guard { gives_way: true, ..Guard::default() });
        }
    }
    let mut needs = vec!["source".to_string(), "name".to_string()];
    // (`address(name)` reads the listing too: in a guard's arithmetic or in what a site writes)
    let addresses = |text: &str| text.contains("address(");
    let asks_address = spec_sites.iter().any(|s| {
        addresses(&s.template.iter().collect::<String>())
            || s.declare.as_ref().is_some_and(|t| addresses(&t.iter().collect::<String>()))
            || s.declare_above.as_ref().is_some_and(|t| addresses(&t.iter().collect::<String>()))
            || s.substitute.iter().any(|e| addresses(&e.template.iter().collect::<String>()))
            || s.guards.iter().any(|g| g.number.as_deref().is_some_and(addresses) || g.holds.as_deref().is_some_and(addresses))
    });
    if !gate.is_empty() || asks_address || spec_sites.iter().any(|s| s.guards.iter().any(|g| g.asm.is_some())) {
        needs.push("asm".into());
    }
    let context_guard = spec_sites.iter().any(|s| s.guards.iter().any(|g| g.macro_free_context));
    if prepend.is_some() || context_guard || spec_sites.iter().any(|s| s.row_table.is_some() || s.declare_above.is_some()) {
        needs.push("header".into());
    }
    if context_guard {
        needs.push("flags".into());
        needs.push("preprocessing".into());
    }
    let order = match rule.get("order") {
        Some(Json::Int(n)) => *n as i128,
        Some(Json::Big(s)) => s.parse().unwrap_or(if s.starts_with('-') { i128::MIN } else { i128::MAX }),
        _ => 1000,
    };
    Ok(Rule {
        id: rule.get("id").and_then(Json::as_str).unwrap_or("").to_string(),
        description: rule.get("description").and_then(Json::as_str).unwrap_or("").to_string(),
        families: texts(rule.get("families").unwrap_or(&Json::Null)),
        archs: texts(rule.get("archs").unwrap_or(&Json::Null)),
        lanes: match rule.get("lanes") {
            Some(l) => texts(l),
            None => LANES.iter().map(|s| s.to_string()).collect(),
        },
        order,
        needs,
        spec: RuleSpec {
            gate,
            condition_without_branch: rule.get("gate").and_then(Json::as_array).is_some_and(|g| g.iter().any(|e| e.get("not_one_branch_per_condition").is_some())),
            sites: spec_sites,
            prepend,
            require_all: matches!(children.get("require_all_sites"), Some(Json::Bool(true))),
            cross: children.get("cross").map(|c| (chars(c.get("family").and_then(Json::as_str).unwrap_or("")), count(c.get("max"), MAX_CHILDREN))),
            all_family: chars(children.get("all").and_then(Json::as_str).unwrap_or("")),
            each,
        },
        nested: children.get("nested").map(|n| (n.get("family").and_then(Json::as_str).unwrap_or("").to_string(), count(n.get("passes"), MAX_PASSES))),
        path: path.to_string(),
    })
}

/// `json.loads` then `compile_rule`, with the sentence a skipped file is listed under.
pub fn parse_rule(text: &str, path: &str) -> Result<Rule, String> {
    let parsed = json::parse(text).map_err(|e| format!("not a valid repair rule: {e}"))?;
    compile_rule(&parsed, path).map_err(|e| format!("not a valid repair rule: {e}"))
}

// ---- where the files are ---------------------------------------------------------------------------------------------

/// One rule file as read: its path (or `builtin:` label) and its text, or the sentence Python's `OSError` or
/// `UnicodeDecodeError` gave.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleFile {
    pub path: String,
    pub text: Result<String, String>,
}

/// The folders rules are read from: the shipped ones first (`None`), then each folder of `DECOMP_REPAIR_RULES`.
pub fn directories() -> Vec<Option<std::path::PathBuf>> {
    let mut out = vec![None];
    if let Some(value) = std::env::var_os(ENVIRONMENT) {
        out.extend(std::env::split_paths(&value).filter(|p| !p.as_os_str().is_empty()).map(Some));
    }
    out
}

/// `[(path, text)]` of the library's own shipped rules, in file order.
pub fn bundled() -> Vec<RuleFile> {
    if let Some(folder) = LOOSE_RULES {
        return builtin_files(std::path::Path::new(folder));
    }
    BUNDLED.iter().map(|(name, text)| RuleFile { path: format!("{BUILTIN_PREFIX}{name}"), text: Ok(text.to_string()) }).collect()
}

/// The folder `DECOMP_REPAIR_SHIPPED_RULES` names; None when it is unset, missing or holds no rule, and then the library's own
/// rules are the shipped ones (a folder removed under a running program never leaves it without rules).
fn shipped_folder() -> Option<std::path::PathBuf> {
    let folder = std::path::PathBuf::from(std::env::var_os(SHIPPED_ENVIRONMENT)?);
    (!folder.as_os_str().is_empty() && !json_paths(&folder).is_empty()).then_some(folder)
}

/// The rules of a folder that stands in for the compiled-in ones, labelled as those are.
fn builtin_files(folder: &std::path::Path) -> Vec<RuleFile> {
    json_paths(folder)
        .iter()
        .map(|p| RuleFile { path: format!("{BUILTIN_PREFIX}{}", p.file_name().unwrap().to_string_lossy()), text: read_text(p) })
        .collect()
}

/// `[(path, text)]` of the shipped rules now: the folder's when one is named, else the library's own.
pub fn shipped() -> Vec<RuleFile> {
    shipped_folder().map_or_else(bundled, |folder| builtin_files(&folder))
}

/// The paths of the `*.json` entries of `folder`, sorted.
pub fn json_paths(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return vec![] };
    let mut paths: Vec<std::path::PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).map_or(false, |n| n.ends_with(".json")))
        .collect();
    paths.sort();
    paths
}

/// `[Errno 21] Is a directory: 'path'`, as Python's `OSError` reads.
fn os_error(path: &std::path::Path, error: &std::io::Error) -> String {
    let message = error.to_string();
    let message = message.rsplit_once(" (os error").map_or(message.clone(), |(m, _)| m.to_string());
    match error.raw_os_error() {
        Some(n) => format!("[Errno {n}] {message}: {}", json::str_repr(&path.to_string_lossy())),
        None => message,
    }
}

/// Text mode reads `\r\n` and a lone `\r` as `\n`.
pub fn universal_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Python's text-mode read: UTF-8, with `\r\n` and `\r` read as `\n`. A decoding failure is worded as `UnicodeDecodeError`.
pub fn read_text(path: &std::path::Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| os_error(path, &e))?;
    match String::from_utf8(bytes) {
        Ok(text) => Ok(universal_newlines(&text)),
        Err(e) => {
            let at = e.utf8_error().valid_up_to();
            let bytes = e.as_bytes();
            let first = bytes[at];
            Err(match e.utf8_error().error_len() {
                Some(n) if n > 1 => format!("'utf-8' codec can't decode bytes in position {}-{}: invalid continuation byte", at, at + n - 1),
                Some(_) => format!(
                    "'utf-8' codec can't decode byte 0x{first:02x} in position {at}: {}",
                    if (0x80..0xc2).contains(&first) || first >= 0xf5 { "invalid start byte" } else { "invalid continuation byte" }
                ),
                None => format!("'utf-8' codec can't decode byte 0x{first:02x} in position {at}: unexpected end of data"),
            })
        }
    }
}

/// Every rule file now on disk, shipped ones first.
pub fn files() -> Vec<RuleFile> {
    let mut out = vec![];
    for folder in directories() {
        match folder {
            None => out.extend(shipped()),
            Some(dir) if dir.is_dir() => {
                for path in json_paths(&dir) {
                    out.push(RuleFile { path: path.to_string_lossy().into_owned(), text: read_text(&path) });
                }
            }
            Some(_) => {}
        }
    }
    out
}

/// `signature`'s entries for the files of one folder.
fn stat_rules(folder: &std::path::Path, out: &mut Vec<(String, u128, u64)>) {
    for path in json_paths(folder) {
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        let ns = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
        out.push((path.to_string_lossy().into_owned(), ns, meta.len()));
    }
}

/// What the rule files are now (path, modification time in ns, size): `loaded` reads them again when it changes.
pub fn signature() -> Vec<(String, u128, u64)> {
    let mut out = vec![];
    for folder in directories() {
        match folder {
            None => match (shipped_folder(), LOOSE_RULES) {
                (Some(folder), _) => stat_rules(&folder, &mut out),
                (None, Some(folder)) => stat_rules(std::path::Path::new(folder), &mut out),
                (None, None) => out.extend(BUNDLED.iter().map(|(n, t)| (format!("{BUILTIN_PREFIX}{n}"), 0, t.len() as u64))),
            },
            Some(dir) if dir.is_dir() => stat_rules(&dir, &mut out),
            Some(_) => {}
        }
    }
    out
}

/// The rules that loaded, in file order, and the files that did not with their sentences (a path listed twice keeps its first
/// place and its last sentence, as a Python dict does).
#[derive(Clone, Debug, Default)]
pub struct Loaded {
    pub rules: Vec<Rule>,
    pub skipped: Vec<(String, String)>,
}

impl Loaded {
    pub fn get(&self, id: &str) -> Option<&Rule> {
        self.rules.iter().find(|r| r.id == id)
    }
}

/// Load `files`: the first file with an id wins, and a second one is skipped with a sentence naming the first.
pub fn load_files(files: &[RuleFile]) -> Loaded {
    let mut out = Loaded::default();
    let mut skip = |out: &mut Loaded, path: &str, sentence: String| match out.skipped.iter_mut().find(|(p, _)| p == path) {
        Some(slot) => slot.1 = sentence,
        None => out.skipped.push((path.to_string(), sentence)),
    };
    for file in files {
        let text = match &file.text {
            Ok(t) => t,
            Err(e) => {
                skip(&mut out, &file.path, format!("not a valid repair rule: {e}"));
                continue;
            }
        };
        match parse_rule(text, &file.path) {
            Err(sentence) => skip(&mut out, &file.path, sentence),
            Ok(rule) => match out.get(&rule.id) {
                Some(first) => {
                    let sentence = format!("the rule id \"{}\" is already used by {}", rule.id, first.path);
                    skip(&mut out, &file.path, sentence);
                }
                None => out.rules.push(rule),
            },
        }
    }
    out
}

/// A file's modification time (ns) and size, or a folder's; None when it can't be read.
fn stamp(path: &std::path::Path) -> Option<(u128, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let ns = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    Some((ns, meta.len()))
}

/// The folders the rules come from, with their stamps: a file added to one, removed or replaced changes its folder's.
type Folders = Vec<(std::path::PathBuf, Option<(u128, u64)>)>;

fn folders() -> Folders {
    let shipped = std::env::var_os(SHIPPED_ENVIRONMENT).map(std::path::PathBuf::from);
    let named = shipped.into_iter().chain(LOOSE_RULES.map(std::path::PathBuf::from)).chain(directories().into_iter().flatten());
    named.map(|folder| (folder.clone(), stamp(&folder))).collect()
}

struct Cached {
    signature: Vec<(String, u128, u64)>,
    folders: Folders,
    loaded: Arc<Loaded>,
    /// The file on disk each rule came from and its stamp when it was read, in the rules' order; None for a compiled-in rule.
    sources: Vec<Option<(std::path::PathBuf, Option<(u128, u64)>)>>,
}

static CACHE: Mutex<Option<Cached>> = Mutex::new(None);

/// The rules now on disk (cached until a file changes).
pub fn load() -> Arc<Loaded> {
    // both are read before the files: a change made meanwhile is seen by the next call
    let folders = folders();
    let sig = signature();
    let mut cache = CACHE.lock().unwrap();
    if let Some(cached) = cache.as_mut() {
        if cached.signature == sig {
            cached.folders = folders;
            return cached.loaded.clone();
        }
    }
    let loaded = Arc::new(load_files(&files()));
    let shipped = shipped_folder().or_else(|| LOOSE_RULES.map(std::path::PathBuf::from));
    let stamps: std::collections::HashMap<&str, (u128, u64)> = sig.iter().map(|(path, ns, size)| (path.as_str(), (*ns, *size))).collect();
    let sources = loaded
        .rules
        .iter()
        .map(|rule| {
            let path = match rule.path.strip_prefix(BUILTIN_PREFIX) {
                Some(name) => shipped.as_ref()?.join(name),
                None => std::path::PathBuf::from(&rule.path),
            };
            let read = stamps.get(path.to_string_lossy().as_ref()).copied();
            Some((path, read))
        })
        .collect();
    *cache = Some(Cached { signature: sig, folders, loaded: loaded.clone(), sources });
    loaded
}

/// The loaded rules and the place in them of rule `id`, None when there is no such rule. Only the rule's own file and the
/// folders are looked at: `load` looks at every file, and with 3,500 of them a caller that runs the rules one by one (the
/// app's draft pass) spent minutes a function listing the same folder.
fn find(id: &str) -> Option<(Arc<Loaded>, usize)> {
    let now = folders();
    if let Some(cached) = CACHE.lock().unwrap().as_ref() {
        if cached.folders == now {
            if let Some(at) = cached.loaded.rules.iter().position(|r| r.id == id) {
                if cached.sources[at].as_ref().map_or(true, |(path, read)| read.is_some() && stamp(path) == *read) {
                    return Some((cached.loaded.clone(), at));
                }
            }
        }
    }
    let loaded = load();
    let at = loaded.rules.iter().position(|r| r.id == id)?;
    Some((loaded, at))
}

/// The repair of one rule (`rule:<id>`), as `repairs` lists it.
pub fn repair(module: &str) -> Option<RuleRepair> {
    let (loaded, at) = find(module.strip_prefix(PREFIX)?)?;
    Some(RuleRepair::new(&loaded.rules[at]))
}

/// A rule as the registry lists a repair: the facts of `REPAIR` plus how to run it.
#[derive(Clone, Debug)]
pub struct RuleRepair {
    /// `rule:<id>`
    pub module: String,
    pub families: Vec<String>,
    pub archs: Vec<String>,
    pub lanes: Vec<String>,
    pub order: i128,
    /// `source`, `name`, and `asm` / `header` when the rule reads them (the caller leaves out what it lacks).
    pub needs: Vec<String>,
    pub description: String,
    /// The file it came from.
    pub path: String,
    pub rule: Rule,
}

/// What a rule repair reads: the function's `source` and `name`, and `asm` and `header` where the caller has them.
#[derive(Clone, Copy, Debug, Default)]
pub struct RuleContext<'a> {
    pub source: &'a str,
    pub name: &'a str,
    pub asm: &'a str,
    pub header: &'a str,
}

impl RuleRepair {
    pub fn new(rule: &Rule) -> RuleRepair {
        RuleRepair {
            module: rule.module(),
            families: rule.families.clone(),
            archs: rule.archs.clone(),
            lanes: rule.lanes.clone(),
            order: rule.order,
            needs: rule.needs.clone(),
            description: rule.description.clone(),
            path: rule.path.clone(),
            rule: rule.clone(),
        }
    }

    /// `[(family, source)]`: the children of the rule for this function.
    pub fn run(&self, ctx: &RuleContext) -> Vec<(String, String)> {
        self.rule.apply(ctx.source, ctx.name, ctx.asm, ctx.header)
    }
}

/// The repairs of every rule now on disk.
pub fn repairs() -> Vec<RuleRepair> {
    load().rules.iter().map(RuleRepair::new).collect()
}

/// `registry.run('rule:<id>', ...)`: the children of one rule, `None` when no loaded rule has that name.
pub fn run(module: &str, ctx: &RuleContext) -> Option<Vec<(String, String)>> {
    let (loaded, at) = find(module.strip_prefix(PREFIX)?)?;
    Some(loaded.rules[at].apply(ctx.source, ctx.name, ctx.asm, ctx.header))
}

/// As `run`, with complete explicit preprocessing inputs. Existing `run` remains fail closed for context guards.
pub fn run_with_context(module: &str, ctx: &RuleContext, header: Option<&str>, flags: Option<&str>, preprocessing: Option<&str>) -> Option<Vec<(String, String)>> {
    let (loaded, at) = find(module.strip_prefix(PREFIX)?)?;
    Some(loaded.rules[at].apply_with_context(ctx.source, ctx.name, ctx.asm, header, flags, preprocessing))
}

/// The listing `decomprepair rules list` prints.
pub fn listing(loaded: &Loaded) -> Json {
    let strings = |v: &[String]| Json::Array(v.iter().map(|s| Json::Str(s.clone())).collect());
    let rules = loaded
        .rules
        .iter()
        .map(|r| {
            Json::Object(vec![
                ("id".into(), Json::Str(r.id.clone())),
                ("module".into(), Json::Str(r.module())),
                ("families".into(), strings(&r.families)),
                ("archs".into(), strings(&r.archs)),
                ("lanes".into(), strings(&r.lanes)),
                ("order".into(), match i64::try_from(r.order) { Ok(n) => Json::Int(n), Err(_) => Json::Big(r.order.to_string()) }),
                ("needs".into(), strings(&r.needs)),
                ("description".into(), Json::Str(r.description.clone())),
                ("source".into(), Json::Str(r.path.clone())),
            ])
        })
        .collect();
    let skipped = loaded
        .skipped
        .iter()
        .map(|(path, why)| Json::Object(vec![("source".into(), Json::Str(path.clone())), ("reason".into(), Json::Str(why.clone()))]))
        .collect();
    Json::Object(vec![("rules".into(), Json::Array(rules)), ("skipped".into(), Json::Array(skipped))])
}

/// What `decomprepair rules check` says of one file: its problems, one sentence each; empty when it is a valid rule.
pub fn check_file(path: &std::path::Path) -> Vec<String> {
    let text = match read_text(path) {
        Ok(t) => t,
        Err(e) => return vec![format!("not a valid repair rule: {e}")],
    };
    match json::parse(&text) {
        Err(e) => vec![format!("not a valid repair rule: {e}")],
        Ok(parsed) => problems(&parsed),
    }
}
