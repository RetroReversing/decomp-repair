"""Generators for arm_value_sink (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001000", "draw", "f"]


def statement(rng):
    v = rng.choice(["s", "t"])
    expr = rng.choice(["r->w << 5", "a + b", "r->w << 5", "g(x)", "x++", "y == 1", "s + 1", "(u32) q->z", "volatile x", "x = 2", "n * 3"])
    cond = rng.choice(["r->flags & 0x80", "c", "x == s", "h(c)", "k = 1", "a < b", "t"])
    then = rng.choice(["dsdx = ~dsdx;", "{ dsdx = ~dsdx; y = 1; }", "{ dsdx = ~dsdx; }", "{ s = 2; }", "z++;", "{ w = s; }", "{ }"])
    k = rng.choice(["0", "0x10", "1u", "n", "0xFFL"])
    other = rng.choice([f"{v} = {k};", f"{{ {v} = {k}; }}", f"{rng.choice(['s', 't', 'u'])} = {k};", f"{{ {v} = {k} }}", f"{v} = {k} + 1;"])
    els = rng.choice(["else", "else", "else", "else  \n", "els"])
    return rng.choice([f"{v} = {expr};", f".{v} = {expr};"] if rng.random() < .05 else [f"{v} = {expr};"]) + \
        f"\n  if ({cond})\n    {then}\n  {els} {other}"


def function(rng, name):
    body = [statement(rng) if rng.random() < .8 else rng.choice(["x = 1;", common.c_text(rng, 4), "/* s = 1; if (c) { } else s = 0; */"]) for _ in range(rng.randint(1, 3))]
    return "void %s(void) {\n  %s\n}\n" % (name, "\n  ".join(body))


def variants(rng):
    name = rng.choice(NAMES)
    parts = [function(rng, n) for n in rng.sample(NAMES, rng.randint(1, 2))]
    if rng.random() < .9 and not any(f" {name}(" in p for p in parts):
        parts.append(function(rng, name))
    if rng.random() < .05:
        parts = [common.c_text(rng, 6)]
    rng.shuffle(parts)
    return ["\n".join(parts), name]


FUNCTIONS = {"arm_value_sink.variants": variants}
