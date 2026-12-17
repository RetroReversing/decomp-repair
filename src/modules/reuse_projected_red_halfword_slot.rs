//! Reuse an initialized color-channel scalar in a separate projected switch arm.
use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms, Scope,
};
use super::reuse_native_triangle_red_halfword::unbraced_arms;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "reuse_projected_red_halfword_slot";
const GREEN: &str = "reuse_projected_green_halfword_slot";
const CLAMPED_GREEN: &str = "reuse_clamped_green_halfword";
type Text = Vec<char>;
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, GREEN, CLAMPED_GREEN],
    needs: &["source", "name", "header"],
    order: 132,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(text: &[char]) -> String {
    text.iter().collect()
}

fn declared_in(text: &[char], at: usize, block: usize) -> bool {
    enclosing_block(text, at as isize, block as isize) == Some(block as isize)
}

fn bounded_write(rhs: &[char]) -> bool {
    let value = spelling(rhs);
    let Some(expression) = value.trim().strip_prefix("(u16)") else {
        return value.trim() == "0xFF";
    };
    let expression = cs(expression.trim());
    re(&format!(r"^{IDENT}$")).search(&expression, 0).is_some()
        || (expression.first() == Some(&'(')
            && close(&expression, 0, '(', ')') == Some(expression.len()))
}

// Every read must sit in a region headed by a standalone assignment.
// Record the regions so a goto that enters after initialization is rejected.
fn live_regions(
    clean: &[char],
    arms: &[Scope],
    uses: &[Span],
    writes: &BTreeSet<usize>,
) -> Option<Vec<Span>> {
    let mut regions = Vec::new();
    for &(at, _) in uses {
        if regions.iter().any(|&(start, end)| start <= at && at < end) {
            continue;
        }
        if !writes.contains(&at) {
            return None;
        }
        regions.push(initialized_region(clean, arm_at(arms, at)?, at, at)?);
    }
    Some(regions)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let mut children = Vec::new();
    for (family, mask, shift, peer_type) in [
        (FAMILY, "0xF800", 8, "s32"),
        (GREEN, "0x7E0", 3, "u16"),
    ] {
        children.extend(channel_variants(source, name, header, family, mask, shift, peer_type));
    }
    children.extend(clamped_green(source, name, header));
    children
}

fn channel_variants(
    source: &[char], name: &[char], header: &[char],
    family: &str, mask: &str, shift: u8, peer_type: &str,
) -> Vec<(Text, Text)> {
    let green = family == GREEN;
    if !contains(source, mask) || !contains(source, "<< 0x10") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let (start, end) = (function.opening, function.end);
    let body = function.body();
    let context = [header, &['\n'], &clean[..start]].concat();
    if contains(&context, "##")
        || green && (body.contains(&'#') || contains(body, "typedef") || re_m(r"^[ \t]*#[ \t]*include\b")
            .search(&context, 0).is_some())
    {
        return vec![];
    }
    for (name, expected) in [
        ("u16", (16, false)),
        ("s16", (16, true)),
        ("s32", (32, true)),
    ] {
        let alias = re(&format!(r"\btypedef\b[^;{{}}]*\b{name}\s*;"));
        let macro_type = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+{name}\b"));
        if macro_type.search(&context, 0).is_some()
            || ((green || alias.search(&context, 0).is_some())
                && scalar(&cs(name), &context, Some(&cs("mips")), &[]) != Some(expected))
        {
            return vec![];
        }
    }
    let Some(mut arms) = switch_arms(clean, start, end) else {
        return vec![];
    };
    arms.extend(unbraced_arms(clean, start, end));
    let (low, high) = if green {
        (format!("({IDENT})"), IDENT.to_owned())
    } else {
        (IDENT.to_owned(), format!("({IDENT})"))
    };
    let packed = re_m(&format!(
        r"^[ \t]*{IDENT}->rg = \(s16\) \({low} \+ \(\(s32\) \({high} << 0x10\) >> 8\)\);\r?$"
    ));
    let scaled = re_m(&format!(
        r"^[ \t]*{IDENT} = \(s32\) \(\(s16\) ({IDENT}) \* {IDENT}\) / 4096;\r?$"
    ));
    let direct = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(u16\) \(\(u32\) \({IDENT} & {mask}\) >> {shift}\);\r?$"
    ));
    let staged = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(u32\) \({IDENT} & {mask}\) >> {shift};\r?\n[ \t]*({IDENT}) = \(u16\) \1;\r?$"
    ));
    let mut channel_arms = BTreeMap::<Text, BTreeSet<Scope>>::new();
    for (pattern, capture) in [(&direct, 1), (&staged, 2)] {
        for hit in finditer(pattern, clean, start, end) {
            if let Some(arm) = arm_at(&arms, span(&hit, capture).0) {
                channel_arms
                    .entry(group(clean, &hit, capture).to_vec())
                    .or_default()
                    .insert(arm);
            }
        }
    }
    let mut packs = BTreeMap::<Text, BTreeSet<usize>>::new();
    for hit in finditer(&packed, clean, start, end) {
        packs
            .entry(group(clean, &hit, 1).to_vec())
            .or_default()
            .insert(span(&hit, 1).0);
    }
    let macro_mentions = |id: &[char]| {
        re_m(&format!(
            r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{}\b",
            spelling(id)
        ))
        .search(&context, 0)
        .is_some()
    };
    let unobservable = |id: &[char]| {
        if address_taken(body, id) || macro_mentions(id) {
            return false;
        }
        if !complex_declarator(body, id) {
            return true;
        }
        if !green {
            return false;
        }
        // A call that begins with two member addresses cannot be a declaration.
        let call = re_m(&format!(
            r"^[ \t]*({IDENT})\(&{IDENT}->{IDENT},[ \t]+&{IDENT}->{IDENT},[ \t]+(?:{IDENT}(?:\.{IDENT})?,[ \t]+)*({})\);\r?$",
            spelling(id),
        ));
        let mut without_arguments = body.to_vec();
        for site in call.find_all(body) {
            if !macro_mentions(group(body, &site, 1)) {
                let (lo, hi) = span(&site, 2);
                without_arguments[lo..hi].fill(' ');
            }
        }
        !complex_declarator(&without_arguments, id)
    };
    let declarations = re_m(&format!(r"^[ \t]*(u16|s32) ({IDENT});[ \t]*\r?\n"));
    let declarations = finditer(&declarations, clean, start, end);
    let all_scaled = finditer(&scaled, clean, start, end);
    let mut children = Vec::new();
    for local in &declarations {
        let id = group(clean, local, 2).to_vec();
        let decl_start = span(local, 2).0;
        let Some(arm) = arm_at(&arms, decl_start) else {
            continue;
        };
        if spelling(group(clean, local, 1)) != "u16"
            || !declared_in(clean, decl_start, arm.0)
            || !channel_arms.get(&id).is_some_and(|found| found.contains(&arm))
            || !unobservable(&id)
            || declarators(body, &id).len() != 1
        {
            continue;
        }
        let Some(packing) = packs.get(&id) else {
            continue;
        };
        if packing.len() < 2 {
            continue;
        }
        let name = spelling(&id);
        let writes = re_m(&format!(r"^[ \t]*({name}) = ([^=;{{}}\r\n]+);\r?$"));
        let writes: BTreeSet<_> = finditer(&writes, clean, arm.0, arm.1)
            .iter()
            .filter(|hit| bounded_write(group(clean, hit, 2)))
            .map(|hit| span(hit, 1).0)
            .collect();
        let tokens = re(&format!(r"\b{name}\b"));
        let uses: Vec<_> = finditer(&tokens, clean, start, end)
            .iter()
            .map(|hit| span(hit, 0))
            .filter(|&(at, _)| at != decl_start)
            .collect();
        if uses.iter().any(|&(at, _)| {
            arm_at(&arms, at) != Some(arm)
                || !(writes.contains(&at)
                    || packing.contains(&at)
                    || all_scaled.iter().any(|hit| span(hit, 1).0 == at))
        }) {
            continue;
        }
        let Some(source_regions) = live_regions(clean, &arms, &uses, &writes) else {
            continue;
        };
        for destination in &declarations {
            let peer = group(clean, destination, 2).to_vec();
            let peer_decl = span(destination, 2).0;
            if spelling(group(clean, destination, 1)) != peer_type
                || !declared_in(clean, peer_decl, start)
                || !channel_arms
                    .get(&peer)
                    .is_some_and(|found| found.len() >= 2 && !found.contains(&arm))
                || !unobservable(&peer)
            {
                continue;
            }
            let Some(peer_packs) = packs.get(&peer) else {
                continue;
            };
            if peer_packs.len() < 2 {
                continue;
            }

            // A peer can be shadowed by a halfword declared at another
            // arm's entry. Its shadow's writes cannot change the outer slot.
            let mut shadows = BTreeMap::new();
            for decl in &declarations {
                let at = span(decl, 2).0;
                if group(clean, decl, 2) == peer && spelling(group(clean, decl, 1)) == "u16" {
                    if let Some(owner) = arm_at(&arms, at) {
                        if owner != arm && declared_in(clean, at, owner.0) {
                            shadows.insert(owner, at);
                        }
                    }
                }
            }
            if declarators(body, &peer).len() != 1 + shadows.len() {
                continue;
            }
            let peer_name = spelling(&peer);
            let token = re(&format!(r"\b{peer_name}\b"));
            let peer_uses: Vec<_> = finditer(&token, clean, start, end)
                .iter()
                .map(|hit| span(hit, 0))
                .filter(|&(at, _)| {
                    at != peer_decl
                        && !arm_at(&arms, at)
                            .and_then(|owner| shadows.get(&owner))
                            .is_some_and(|&decl| decl <= at)
                })
                .collect();
            if peer_uses.iter().any(|&(at, _)| {
                arm_at(&arms, at).is_none_or(|peer_arm| peer_arm == arm || peer_arm.2 != arm.2)
            }) {
                continue;
            }
            let peer_assignments = re_m(&format!(r"^[ \t]*({peer_name}) = ([^=;{{}}\r\n]+);\r?$"));
            let proven_peer_writes = finditer(&peer_assignments, clean, start, end)
                .iter()
                .filter(|hit| token.search(group(clean, hit, 2), 0).is_none())
                .map(|hit| span(hit, 1).0)
                .collect();
            let Some(peer_regions) = live_regions(clean, &arms, &peer_uses, &proven_peer_writes)
            else {
                continue;
            };
            let peer_arms: BTreeSet<_> = peer_uses
                .iter()
                .filter_map(|&(at, _)| arm_at(&arms, at))
                .collect();
            if channel_arms[&peer].intersection(&peer_arms).count() < 2 {
                continue;
            }
            let mut regions = source_regions.clone();
            regions.extend(peer_regions);
            if !jumps_stay_in_arm(clean, start, end, &arms, &peer_arms, arm, &regions) {
                continue;
            }
            let (lo, hi) = span(local, 0);
            let mut edits: Vec<Edit> = vec![(lo, hi, vec![])];
            edits.extend(uses.iter().map(|&(lo, hi)| (lo, hi, peer.clone())));
            children.push((cs(family), edit(source, &edits)));
            if children.len() == 8 {
                return children;
            }
        }
    }
    children
}

fn clamped_green(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    use super::integer_repair_support::macro_argument_mentions;
    use super::pattern_repairs::rstrip;

    if !contains(source, " & 0x7E0") || !contains(source, " >= 0x100)") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = part.body();
    let (start, end) = (part.opening, part.end);
    let context = [&clean[..start], &['\n'], &super::csource::blank(header)].concat();
    if body.contains(&'#') || contains(&context, "##")
        || re(r"\b(?:typedef|_Atomic|asm|__asm__?)\b").search(body, 0).is_some()
        || re_m(r"^[ \t]*#[ \t]*(?:include\b|(?:define|undef)[ \t]+(?:s16|u16|s32|u32)\b)")
            .search(&context, 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u16|s16)\s*;")
            .search(&context, 0).is_some()
        || [("s16", (16, true)), ("u16", (16, false)), ("s32", (32, true)), ("u32", (32, false))].into_iter()
            .any(|(ty, bits)| scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some(bits))
    {
        return vec![];
    }
    let Some(mut arms) = switch_arms(clean, start, end) else { return vec![] };
    arms.extend(unbraced_arms(clean, start, end));
    let locals = re_m(&format!(r"^[ \t]*(u16|s16) ({IDENT});\r?$"));
    let locals: BTreeMap<_, _> = finditer(&locals, clean, start, end).iter()
        .filter_map(|m| {
            let at = span(m, 2).0;
            (declared_in(clean, at, start)
                && matches!(rstrip(&clean[..span(m, 0).0]).last(), Some(';' | '{' | '}')))
                .then(|| (group(clean, m, 2).to_vec(), (group(clean, m, 1).to_vec(), at)))
        })
        .collect();
    let definitions = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\\r?\n)*");
    let definitions = definitions.find_all(&context);
    let normalized = re_m(&format!(r"^[ \t]*{IDENT}->s = {IDENT}\(({IDENT})\);\r?$"));
    let normalized: Vec<_> = finditer(&normalized, clean, start, end).iter().map(|m| span(m, 1)).collect();
    let private = |role: &[char], at: usize, word: &crate::pyre::Regex| {
        if address_taken(body, role)
            || declarators(body, role) != [at - start - 1]
            || definitions.iter().any(|def| word.search(group(&context, def, 0), 0).is_some())
            || macro_argument_mentions(&context, body, word)
        {
            return false;
        }
        let mut declarations = body.to_vec();
        for &(lo, hi) in &normalized {
            if &clean[lo..hi] == role {
                declarations[lo - start - 1..hi - start - 1].fill(' ');
            }
        }
        !complex_declarator(&declarations, role)
    };
    let decode = re_m(&format!(
        r"^[ \t]*({IDENT}) = \((?:u16|s16)\) \(\(u32\) \({IDENT} & 0x7E0\) >> 3\);\r?$"
    ));
    let decodes = finditer(&decode, clean, start, end);
    let mut donors = BTreeMap::<Text, BTreeSet<Scope>>::new();
    for hit in &decodes {
        let role = group(clean, hit, 1);
        if let Some(arm) = arm_at(&arms, span(hit, 1).0) {
            donors.entry(role.to_vec()).or_default().insert(arm);
        }
    }
    let pack = re_m(&format!(r"^[ \t]*{IDENT}->rg = \(s16\) \(({IDENT}) \+ {IDENT}\);\r?$"));
    let mut children = Vec::new();
    let find_roles = |word: &crate::pyre::Regex, decl| {
        finditer(word, clean, start, end).iter().map(|m| span(m, 0))
            .filter(|&(at, _)| at != decl).collect::<Vec<_>>()
    };
    let ranges = |role_name: &str, word: &crate::pyre::Regex, sites: &[Span]| {
        let assignments = re_m(&format!(r"^[ \t]*({role_name}) = ([^;={{}}\r\n]+);\r?$"));
        let writes = finditer(&assignments, clean, start, end).iter()
            .filter(|m| word.search(group(clean, m, 2), 0).is_none())
            .map(|m| span(m, 1).0).collect();
        live_regions(clean, &arms, sites, &writes)
    };
    for hit in finditer(&pack, clean, start, end) {
        let packed = span(&hit, 1);
        let old = group(clean, &hit, 1);
        let Some((ty, old_decl)) = locals.get(old) else { continue };
        let Some(arm) = arm_at(&arms, packed.0) else { continue };
        let old_name = spelling(old);
        let old_word = re(&format!(r"\b{old_name}\b"));
        if ty != &cs("u16") || !private(old, *old_decl, &old_word) {
            continue;
        }
        let sites = find_roles(&old_word, *old_decl);
        let local: Vec<_> = sites.iter().copied().filter(|&(at, _)| arm_at(&arms, at) == Some(arm)).collect();
        let [raw, scale, store, clamp, final_read] = local.as_slice() else { continue };
        if *final_read != packed || !decodes.iter().any(|m| span(m, 1) == *raw) {
            continue;
        }
        let staged = re_m(&format!(concat!(
            r"^[ \t]*({id}) = \(s32\) \(\(s16\) ({old}) \* {id}\) / 4096;\r?\n",
            r"[ \t]*({old}) = \(u16\) \1;\r?\n",
            r"[ \t]*if \(\(s16\) \1 >= 0x100\) \{{\r?\n",
            r"[ \t]*({old}) = 0xFF;\r?\n[ \t]*\}}",
        ), id = IDENT, old = old_name));
        if !finditer(&staged, clean, raw.1, packed.0).iter().any(|m| {
            [span(m, 2), span(m, 3), span(m, 4)] == [*scale, *store, *clamp]
        }) {
            continue;
        }
        let Some(old_ranges) = ranges(&old_name, &old_word, &sites) else { continue };
        for (peer, peer_scopes) in &donors {
            let Some((ty, decl)) = locals.get(peer) else { continue };
            let peer_name = spelling(peer);
            let word = re(&format!(r"\b{peer_name}\b"));
            if ty != &cs("s16") || peer_scopes.len() < 2 || !private(peer, *decl, &word) {
                continue;
            }
            let sites = find_roles(&word, *decl);
            if sites.iter().any(|&(at, _)| arm_at(&arms, at).is_none_or(|owner| owner == arm || owner.2 != arm.2)) {
                continue;
            }
            let Some(mut regions) = ranges(&peer_name, &word, &sites) else { continue };
            regions.extend(old_ranges.iter().copied());
            let used = sites.iter().filter_map(|&(at, _)| arm_at(&arms, at)).collect();
            if !jumps_stay_in_arm(clean, start, end, &arms, &used, arm, &regions) {
                continue;
            }
            // The scale already reads the signed interpretation of these
            // bits. Keep the unsigned interpretation at the output store.
            let mut edits: Vec<Edit> = local[..4].iter().map(|&(lo, hi)| (lo, hi, peer.clone())).collect();
            edits.push((packed.0, packed.1, cs(&format!("((u16){peer_name})"))));
            children.push((cs(CLAMPED_GREEN), edit(source, &edits)));
            if children.len() == 8 {
                return children;
            }
        }
    }
    children
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "reuse_projected_red_halfword_slot.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_a_signed_halfword_for_one_clamped_green_path() {
        let src = concat!(
            "void draw(int mode) {\nu16 green;\ns16 peer;\ns32 scaled;\nswitch (mode) {\n",
            "case 1:\n{\npeer = (s16) ((u32) (raw1 & 0x7E0) >> 3);\nout->rg = (s16) (peer + high);\n}\nbreak;\n",
            "case 2:\n{\npeer = (u16) ((u32) (raw2 & 0x7E0) >> 3);\nout->rg = (s16) (peer + high);\n}\nbreak;\n",
            "case 3:\n{\ngreen = (u16) ((u32) (raw3 & 0x7E0) >> 3);\nif (factor != 4096) {\n",
            "scaled = (s32) ((s16) green * factor) / 4096;\ngreen = (u16) scaled;\n",
            "if ((s16) scaled >= 0x100) {\ngreen = 0xFF;\n}\n}\n",
            "out->rg = (s16) (green + high);\n}\nbreak;\ndefault:\nbreak;\n}\n}\n",
        );
        let header = cs("typedef short s16; typedef unsigned short u16; typedef int s32; typedef unsigned int u32;");
        let propose = |input: &str| clamped_green(&cs(input), &cs("draw"), &header);
        let expected = src.replace("green = ", "peer = ").replace("(s16) green *", "(s16) peer *")
            .replace("(green + high)", "(((u16)peer) + high)");
        assert_eq!(propose(src), [(cs(CLAMPED_GREEN), cs(&expected))]);
        for input in [
            src.replace("if (factor", "hold = peer;\nif (factor"),
            src.replace("case 2:\n{\npeer =", "case 2:\n{\nhold = peer;\npeer ="),
            src.replace("u16 green;", "volatile u16 green;"),
            src.replace("green = 0xFF;", "green = 0xFE;"),
            src.replace("default:\nbreak;", "default:\nobserve(&peer);\nbreak;"),
        ] {
            assert!(propose(&input).is_empty(), "{input}");
        }
    }

    const SOURCE: &str = concat!(
        "void draw(int mode) {\ns32 red;\ns32 raw;\ns32 value;\n",
        "switch (mode) {\n",
        "case 1:\n{\n",
        "red = (u16) ((u32) (color & 0xF800) >> 8);\n",
        "dst->rg = (s16) (green + ((s32) (red << 0x10) >> 8));\n",
        "}\nbreak;\ncase 2:\n{\n",
        "red = (u16) ((u32) (color & 0xF800) >> 8);\n",
        "dst->rg = (s16) (green + ((s32) (red << 0x10) >> 8));\n",
        "}\nbreak;\ncase 3:\n{\nu16 shortRed;\n",
        "if (visible) {\n",
        "raw = (u32) (color & 0xF800) >> 8;\n",
        "shortRed = (u16) raw;\n",
        "if (light != 0x1000) {\n",
        "value = (s32) ((s16) shortRed * light) / 4096;\n",
        "shortRed = (u16) value;\nif (value >= 0x100) {\nshortRed = 0xFF;\n}\n}\n",
        "dst->rg = (s16) (green + ((s32) (shortRed << 0x10) >> 8));\n",
        "}\nif (overlay) {\n",
        "shortRed = (u16) ((u32) (color2 & 0xF800) >> 8);\n",
        "dst->rg = (s16) (green + ((s32) (shortRed << 0x10) >> 8));\n",
        "}\n}\nbreak;\ncase 4:\n{\nu16 red;\n",
        "red = (u16) ((u32) (other & 0xF800) >> 8);\n",
        "dst->rg = (s16) (green + ((s32) (red << 0x10) >> 8));\n",
        "}\nbreak;\n}\n}\n"
    );

    #[test]
    fn reuses_a_word_after_two_independent_halfword_decodes() {
        let expect = SOURCE
            .replace("u16 shortRed;\n", "")
            .replace("shortRed", "red");
        assert_eq!(
            variants(&cs(SOURCE), &cs("draw"), &[]),
            vec![(cs(FAMILY), cs(&expect))]
        );
    }

    const GREEN_TYPES: &str = "typedef unsigned short u16; typedef short s16; typedef int s32;";

    fn green_source() -> String {
        SOURCE.replace("s32 red;", "u16 greenSlot;")
            .replace("shortRed", "shortGreen")
            .replace("red", "greenSlot")
            .replace("0xF800) >> 8", "0x7E0) >> 3")
            .replace("green + ((s32) (greenSlot << 0x10)", "greenSlot + ((s32) (red << 0x10)")
            .replace("green + ((s32) (shortGreen << 0x10)", "shortGreen + ((s32) (red << 0x10)")
    }

    #[test]
    fn reuses_a_green_halfword_in_the_independent_projected_arm() {
        let source = green_source().replacen(
            "dst->rg = (s16) (greenSlot + ((s32) (red << 0x10) >> 8));",
            concat!(
                "dst->rg = (s16) (greenSlot + ((s32) (red << 0x10) >> 8));\n",
                "payload(&dst->rg, &dst->ba, red, greenSlot);",
            ),
            1,
        );
        let expected = source.replace("u16 shortGreen;\n", "").replace("shortGreen", "greenSlot");
        assert_eq!(variants(&cs(&source), &cs("draw"), &cs(GREEN_TYPES)), vec![(cs(GREEN), cs(&expected))]);
    }

    #[test]
    fn requires_disjoint_green_halves_and_ordinary_halfword_storage() {
        let source = green_source();
        for negative in [
            source.replace("u16 shortGreen;", "volatile u16 shortGreen;"),
            source.replace("u16 greenSlot;\n", "s32 greenSlot;\n"),
            source.replace("raw = (u32)", "touch(&shortGreen);\nraw = (u32)"),
            source.replace("raw = (u32)", "touch(greenSlot);\nraw = (u32)"),
            source.replace("raw = (u32)", "goto bypass;\nraw = (u32)")
                .replace("if (light != 0x1000)", "bypass:\nif (light != 0x1000)"),
        ] {
            assert!(variants(&cs(&negative), &cs("draw"), &cs(GREEN_TYPES)).is_empty());
        }
    }

    #[test]
    fn rejects_unbounded_writes_observable_storage_and_skipped_initialization() {
        for changed in [
            SOURCE.replace("shortRed = (u16) value;", "shortRed = value;"),
            SOURCE.replace("shortRed = (u16) value;", "shortRed = (u16) value + light;"),
            SOURCE.replace("raw = (u32)", "touch(&shortRed);\nraw = (u32)"),
            SOURCE
                .replace("if (visible) {\n", "if (visible) {\ngoto pack;\n")
                .replacen(
                    "dst->rg = (s16) (green + ((s32) (shortRed << 0x10) >> 8));",
                    "pack:\ndst->rg = (s16) (green + ((s32) (shortRed << 0x10) >> 8));",
                    1,
                ),
            SOURCE.replace("shortRed = (u16) raw;", "shortRed = (u16) raw;\nuse(red);"),
            SOURCE.replace("case 1:\n{\n", "case 1:\n{\nuse(red);\n"),
        ] {
            assert!(
                variants(&cs(&changed), &cs("draw"), &[]).is_empty(),
                "{changed}"
            );
        }
    }

    #[test]
    fn honors_declared_halfword_and_word_types() {
        assert!(variants(&cs(SOURCE), &cs("draw"), &cs("typedef unsigned char u16;")).is_empty());
        assert!(variants(
            &cs(SOURCE),
            &cs("draw"),
            &cs("typedef volatile signed int s32;")
        )
        .is_empty());
    }
}
