"""Generators for rule_mining (tests/module_diff.py): `rewrite` gets a C function and the same function with one small statement
changed (volatile casts, swapped operands, casts dropped...), sometimes with a second change, a changed signature or a new name,
so mined rules, refusals and 'does not reproduce' answers all occur. `rule` and `_pattern` get encoded token text, `_tokens`
and `identifier` plain text. WRAPPERS flatten `rule`'s dict into (id, families, match, replace, archs, description)."""
from decomprepair import rule_mining

from .common import c_text

NAMES = ["x", "y", "a", "b", "v", "tmp", "D_80001000", "func_80002000", "arg0", "s32x", "_u", "count"]
EDITS = [
    ("return *(s32 *){a};", "return *(volatile s32 *){a};"),
    ("{v} = {a} + {b};", "{v} = {b} + {a};"),
    ("{v} = (s32){a};", "{v} = {a};"),
    ("{v} = {a};", "{v} = {a} + 0;"),
    ("if ({a} < {b}) {{ {v} = 1; }}", "if ({b} > {a}) {{ {v} = 1; }}"),
    ("{f}({a}, {b});", "{f}({b}, {a});"),
    ("{v} = {a} * 2;", "{v} = {a} << 1;"),
    ("{v} = {a};", "{v} = {b};"),
    ("{v} = {a} & 0xFF;", "{v} = (u8){a};"),
    ("{v} = {a} + 1;", "{v} = 1 + {a};"),
    ("{v} = *{a};", "{v} = *(volatile s32 *){a};"),
    ("{v} = 0;", "{v} = 1;"),
    ("{v} = {a} ? {b} : 0;", "if ({a}) {{ {v} = {b}; }} else {{ {v} = 0; }}"),
    ("{v} = \"s\";", "{v} = \"t\";"),
    ("while ({a}) {{ {v}++; }}", "for (; {a}; ) {{ {v}++; }}"),
    ("{a}[{b}] = {v};", "*({a} + {b}) = {v};"),
    ("{v} = {a} + 2;", "{v} = {a} + 3;"),
    ("{v} = {a};", "{v} = {a}; // note"),
    ("{v};", "{v} = {v};"),
    ("{v} = {a} - {b};", "{v} = -({b} - {a});"),
]
OTHER = ["{v} = 0;", "{f}({a});", "return {v};", "{v} = {v} + 1;", "if ({a}) {{ {b} = 2; }}", "{a} = {b};"]


def _fill(rng, text, env):
    return text.format(**env)


def _body(rng, env, edit):
    n = rng.randint(0, 3)
    pre = [rng.choice(OTHER) for _ in range(n)]
    post = [rng.choice(OTHER) for _ in range(rng.randint(0, 2))]
    return pre, post


def rewrite_args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    env = {k: rng.choice(NAMES) for k in "vabf"}
    old, new = rng.choice(EDITS)
    pre, post = _body(rng, env, None)
    fill = lambda t: _fill(rng, t, env)
    lead = "".join(f"    {fill(t)}\n" for t in pre)
    tail = "".join(f"    {fill(t)}\n" for t in post)
    before = f"s32 {name}(s32 a, s32 b) {{\n{lead}    {fill(old)}\n{tail}}}\n"
    new_text = fill(new)
    k = rng.random()
    if k < .07:
        after_lead = lead + f"    {fill(rng.choice(OTHER))}\n"
    elif k < .12:
        after_lead = lead.replace("\n", "\n", 1)
        tail = tail + f"    {fill(rng.choice(OTHER))}\n"
    else:
        after_lead = lead
    after = f"s32 {name}(s32 a, s32 b) {{\n{after_lead}    {new_text}\n{tail}}}\n"
    if rng.random() < .04:
        after = after.replace("s32 a,", "s32 c,", 1)
    if rng.random() < .03:
        after = c_text(rng)
    if rng.random() < .03:
        before = before.replace("s32 " + name, "s32 g", 1)
    return [before, after, name if rng.random() < .95 else "g"]


def tokens_args(rng):
    return [c_text(rng, 20) + rng.choice(["", "// c\n", "/* x */", " 0x1F 1.5f \"s\" 'c' <<= -> "])]


def identifier_args(rng):
    return [c_text(rng, 8), c_text(rng, 8)]


def _encoded(rng):
    out = []
    for _ in range(rng.randint(1, 8)):
        k = rng.random()
        if k < .35:
            out.append(f"${rng.randint(0, 3)}")
        elif k < .45:
            out.append(f"#{rng.randint(0, 2)}")
        else:
            out.append(rng.choice(["=", ";", "return", "*", "(", ")", "s32", "volatile", "if", "{", "}", "<<", "+", "0", "1", "x1", "->", "0x1F", "é"]))
    return out


def pattern_args(rng):
    return [_encoded(rng)]


def rule_args(rng):
    old, new = _encoded(rng), _encoded(rng)
    archs = rng.choice([[], ["mips"], ["mips", "zz", "arm"], ["x86", "ppc"]])
    return [" ".join(old), " ".join(new) if rng.random() < .9 else "  ".join(new), archs, rng.choice(["", "", "d one"])]


def _rule(old, new, archs, description):
    r = rule_mining.rule(old, new, archs, description)
    return (r["id"], r["families"], r["sites"][0]["match"], r["sites"][0]["replace"], r.get("archs", []), r.get("description", ""))


FUNCTIONS = {"rule_mining.rewrite": rewrite_args, "rule_mining._tokens": tokens_args, "rule_mining.identifier": identifier_args,
             "rule_mining._pattern": pattern_args, "rule_mining.rule": rule_args}
WRAPPERS = {"rule_mining.rule": _rule}
