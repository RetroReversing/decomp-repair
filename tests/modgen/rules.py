"""Generators for rules (tests/module_diff.py): `rules.apply` runs a rule built from the same flat fields the Rust takes (WRAPPERS),
with abs-idiom-like and assignment-shaped sites over C functions; `_asm_has` and `_fail_on_repeated_group` run on their own text.
A rule is `[gate, sites, prepend, all_family, each]`: gate = [[item, ...], ...] with item = [ops, argc|None, arg0..arg3|None];
site = [match, guards, replace] with guard = [kind, group, [others]]; prepend = None | [pattern, text]; each = None | [family, over, max]."""
import re

from decomprepair import rules

IDENT = r"@IDENT@"
SITES = [
    (r"^(?P<lead>[ \t]*)if\s*\(\s*(?P<var>@IDENT@)\s*<\s*0\s*\)\s*\{\s*(?P=var)\s*=\s*-\s*(?P=var)\s*;\s*\}(?!\s*else\b)",
     [["declared_type", "var", []]], "{lead}{var} = abs({var});"),
    (r"^(?P<lead>[ \t]*)(?P<var>@IDENT@)\s*=\s*(?P<expr>[^;{}]+?)\s*;[ \t]*\n[ \t]*if\s*\(\s*(?P<test>[^;{}]+?)\s*<\s*0\s*\)\s*\{\s*(?P=var)\s*=\s*-\s*(?P=var)\s*;\s*\}(?!\s*else\b)",
     [["group_equals_any", "test", ["var", "expr"]], ["declared_type", "var", []]], "{lead}{var} = abs({expr:strip});"),
    (r"(?P<a>@IDENT@)\s*=\s*(?P<b>@IDENT@)\s*\+\s*(?P<c>@IDENT@)\s*;", [], "{a} = {c} + {b};"),
    (r"(?P<t>@INTEGER@)\s+(?P<n>@IDENT@)\s*;", [["declared_type", "n", []]], "{t:strip} {n:strip} = 0;"),
    (r"\b(?P<f>@IDENT@)\((?P<x>[^()]*)\)\s*;", [], "{f}({x:strip}, 0);"),
    (r"return\s+(?P<v>@IDENT@)\s*;", [["group_equals_any", "v", ["v"]]], "return ({v});"),
    (r"(?P<x>x)\s*=\s*(?P<y>y)", [["group_equals_any", "x", ["y"]]], "{x} = {y}"),
]
ASM = ["/* 1 */ negu $v0, $a0", "/* 2 */ subu $v0, $zero, $a0", "/* 3 */ sub $t0, $zero, $t1", "/* 4 */ subu $v0, $a1, $a0",
       "/* 5 */ addu $v0, $a0, $a1", "/* 6 */ neg.s $f0, $f2", "/* 7 */ neg $v0,$a0", "/* 8 */  sub  $v0 , $zero , $a0", "/* a */ nop", "/* b */ jr $ra",
       "negu $v0, $a0", "/* c */ lw $v0, 0($a0)", ""]
TYPES = ["s32", "int", "u8", "unsigned  short", "float", "s16", "signed char", "f32", "unsigned int", "char"]
ITEMS = [[["negu"], None, None, None, None, None], [["neg"], None, None, None, None, None],
         [["subu", "sub"], 3, None, "$zero", None, None], [["sub"], 3, None, "$zero", None, None], [["addu"], 3, None, None, None, None],
         [["lw"], 2, "$v0", None, None, None], [["nop"], 0, None, None, None, None], [["jr"], None, "$ra", None, None, None],
         [["subu"], 3, "$v0", "$zero", "$a0", None], [["neg.s"], None, None, None, None, None]]


def _site(rng):
    v = rng.choice(["x", "y", "d", "tmp"])
    lead = rng.choice(["    ", "\t", ""])
    expr = rng.choice(["a - b", "foo(1)", v, "p->x", "a + 1", " b "])
    cond = rng.choice([v, v, expr, "other"])
    tail = rng.choice(["", "", "", " else { z = 0; }", "\n    else y = 1;"])
    k = rng.random()
    if k < .25:
        return f"{lead}{v} = {expr};\n{lead}if ({cond} < 0) {{ {v} = -{v}; }}{tail}"
    if k < .45:
        return f"{lead}if ({v} < 0) {{\n{lead}    {v} = - {v};\n{lead}}}{tail}"
    if k < .6:
        return f"{lead}{v} = {rng.choice(['a', 'b', 'c'])} + {rng.choice(['a', 'b', 'c'])};"
    if k < .72:
        return f"{lead}{rng.choice(['foo', 'bar'])}({rng.choice(['', 'x', ' y ', 'a, b'])});"
    if k < .82:
        return f"{lead}return {rng.choice(['x', 'y', 'v'])};"
    if k < .9:
        return f"{lead}x = y"
    return f"{lead}{rng.choice(TYPES)} {v};"


def _function(rng, name):
    decls = "".join(f"    {rng.choice(TYPES)} {v};\n" for v in ["x", "y", "d", "tmp"] if rng.random() < .7)
    body = "\n".join(_site(rng) for _ in range(rng.randint(1, 5)))
    proto = rng.choice(["", "", "int abs(int);\n", "extern s32 abs(s32 x);\n", "int foo(int);\n"])
    pre = rng.choice(["", "", "", "#define K 1\n"]) if rng.random() < .1 else ""
    return f"{pre}{proto}void {name}(s32 a, s32 b) {{\n{decls}{body}\n}}\n"


def _rule(rng):
    picks = rng.sample(SITES, rng.randint(1, 3))
    sites = [[m, g, r] for m, g, r in picks]
    gate = [] if rng.random() < .4 else [[rng.choice(ITEMS) for _ in range(rng.randint(1, 3))] for _ in range(rng.randint(1, 2))]
    prepend = None if rng.random() < .5 else rng.choice([[r"(?:int|s32)[ \t]+abs\s*\(", "int abs(int);\n"], [r"foo", "int foo(int);\n"]])
    all_family = rng.choice(["fam_all", "fam_all", ""])
    each = None
    if rng.random() < .75 or not all_family:
        each = ["fam_one", rng.choice([0, 0, 1, 2]), rng.choice([1, 2, 7, 16])]
    return gate, sites, prepend, all_family, each


def apply_args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    asm = "\n".join(rng.choice(ASM) for _ in range(rng.randint(0, 4)))
    header = rng.choice(["", "", "int abs(int);", "extern int foo(int);"])
    src = _function(rng, name)
    return [src, name if rng.random() < .95 else "g", asm, header, *_rule(rng)]


def _build(gate, sites, prepend, all_family, each):
    families = [f for f in (all_family, each[0] if each else "") if f]
    children = {}
    if all_family:
        children["all"] = all_family
    if each:
        children["each"] = {"family": each[0], "when_sites_over": each[1], "max": each[2]}
    rule = {"schema": 1, "id": "t", "families": families, "children": children,
            "gate": [{"asm_has": [{"op": i[0], **({"argc": i[1]} if i[1] is not None else {}),
                                   **{f"arg{k}": i[2 + k] for k in range(4) if i[2 + k] is not None}} for i in entry]} for entry in gate],
            "sites": [{"match": m, "where": [{"group_equals_any": {"group": g[1], "of": g[2]}} if g[0] == "group_equals_any"
                                             else {"declared_type": {"group": g[1], "kind": "integer"}} for g in guards], "replace": r}
                      for m, guards, r in sites]}
    if prepend:
        rule["prepend_unless_declared"] = {"pattern": prepend[0], "text": prepend[1]}
    return rules.compile_rule(rule)


def _apply(source, name, asm, header, gate, sites, prepend, all_family, each):
    return rules.apply(_build(gate, sites, prepend, all_family, each), source, name, asm, header)


def asm_has_args(rng):
    asm = "\n".join(rng.choice(ASM) for _ in range(rng.randint(0, 4)))
    return [asm, [rng.choice(ITEMS) for _ in range(rng.randint(1, 3))]]


def _asm_has(asm, items):
    wanted = [{"op": i[0], **({"argc": i[1]} if i[1] is not None else {}), **{f"arg{k}": i[2 + k] for k in range(4) if i[2 + k] is not None}}
              for i in items]
    return rules._asm_has(asm, wanted)


PATTERNS = [r"(a+)+", r"(a+)b", r"((a)b)*", r"(a*b)+c", r"(?:ab+)c", r"(a{2,3})+", r"([+*]+)x", r"(a(b+))", r"\(a+\)+", r"(a)(b+)*", r"((a))+",
            r"[(]a+[)]+", r"(a|b)+", r"(?P<x>a{3})*", r"((x+)y)z", r"(a+)\)+", r"(((a)+))", r"x(y)*", r"(a+", r"a+)+", r"[(a+)+]"]


def repeated_args(rng):
    p = rng.choice(PATTERNS)
    if rng.random() < .3:
        p = "".join(rng.choice("()+*{}[]\\ab0123,") for _ in range(rng.randint(0, 14)))
    return [p]


FUNCTIONS = {"rules.apply": apply_args, "rules._asm_has": asm_has_args, "rules._fail_on_repeated_group": repeated_args}
WRAPPERS = {"rules.apply": _apply, "rules._asm_has": _asm_has}
