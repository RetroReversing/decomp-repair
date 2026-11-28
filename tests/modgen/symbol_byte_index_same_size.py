"""Generators for symbol_byte_index_same_size (tests/module_diff.py): word tables indexed with m2c's byte step."""
from .wave3_m_common import func

SYMS = [("D_80122530", "f32"), ("D_80122540", "u16"), ("tbl", "s32"), ("big", "f64"), ("one", "s8"), ("q", "u64")]


def variants(rng):
    lines, decls = [], []
    for sym, kind in rng.sample(SYMS, rng.randint(1, 3)):
        if rng.random() < .93:
            decls.append(rng.choice([f"extern {kind} {sym};", f"extern const {kind} {sym} ;", f"extern  {kind}  {sym};", f"extern {kind} {sym}[4];"]))
        for _ in range(rng.randint(1, 3)):
            expr = rng.choice(["g(arg0)", "arg0", "i", "(a + b)", "a + b", "f(x, (y))", "g(arg0", "n ", "7", " x"])
            step = rng.choice(["* 4", "* 4", "* 2", "* 8", "* 1", "* 12", "<< 2", "<< 1", "<< 3", "<< 0", "*4", "<<2", "* 0", "* 99999999999999999999999999999999999999999", "<< 90"])
            sp = rng.choice(["", " ", "  "])
            tail = rng.choice([")", " )", ")", "))", ""])
            lines.append(f"*{sp}(&{sp}{sym} + ({expr} {step}{tail} = (f32) best;")
    body = "\n    ".join(lines)
    header = "\n".join(decls[:1]) if rng.random() < .3 else ""
    source = "\n".join(decls[1:] if header else decls) + "\n" + func(rng, body)
    return [source, "func_80001234" if rng.random() < .95 else "nope", header]


FUNCTIONS = {"symbol_byte_index_same_size.variants": variants}
