"""Generators for chain_weight_scope (tests/module_diff.py): straight-line runs of simple scalar assignments where a flag is
defined, a neighbour follows, and a later statement reads it (the chain), with calls, loops, control flow, a later reuse of the
flag's name (the phase split), volatile and asm sometimes in the way."""
import random
from .integer_lifetime_repairs import NAME, function, pick

VARS = ["flag", "shape", "count", "frame", "mask", "idx"]
RHS = ["frame < limit", "rec->shape", "tbl[shape & 0x7fff]", "base + extra", "0", "3", "arg", "{v} + 1", "-{v}", "{v} << 2"]


def simple(rng, vs, reads=None):
    v = pick(rng, vs)
    r = pick(rng, RHS)
    u = reads or pick(rng, vs)
    return f"{v} = {r.format(v=u)};" if rng.random() < .85 else f"{v} {pick(rng, ['&=', '|=', '+='])} {u};"


def chain_function(rng):
    vs = rng.sample(VARS, rng.randint(3, 5))
    lines = [f"void {NAME}(u32 frame, s32 extra) {{"]
    lines += [f"  {pick(rng, ['s32', 's32', 'u32', 'int'])} {v};" for v in vs if v != "frame"]
    lines.append("  Rec *rec;")
    for _ in range(rng.randint(0, 2)):
        lines.append("  " + pick(rng, ["rec = gRec;", "rec->x = 1;", "step();"]))
    flag = vs[0]
    for k in range(rng.randint(3, 7)):
        if k == 1 or rng.random() < .15:
            lines.append(f"  {flag} = {pick(rng, RHS).format(v='frame')};" if k else f"  {flag} = frame < 3;")
        elif rng.random() < .35:
            lines.append(f"  frame &= -{flag};")
        else:
            lines.append("  " + simple(rng, vs))
        if rng.random() < .12:
            lines.append("  " + pick(rng, ["consume(a, b);", "i++;", "if (a) { b = 1; }", "while (a) a--;", "again:", "goto out;",
                                         "do { a = 1; } while (0);", "{ a = 2; b = 3; }", "if (a) b = 1; else b = 2;",
                                         "switch (a) { case 1: b = 1; break; }", "return;", "x--;", "volatile int w;", "asm(\"nop\");"]))
    if rng.random() < .6:
        lines.append(f"  {flag} = base + extra;")
        lines.append(f"  consume({flag}, {flag}, {flag});")
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    src = chain_function(rng) if rng.random() < .85 else function(rng)
    if rng.random() < .03:
        src = src.replace("  ", "  /*__repair_chain_scope*/", 1)
    return [src, NAME if rng.random() < .97 else "g", pick(rng, ["", "", "#define K 1\n", "Rec *gRec;\n"])]


FUNCTIONS = {"chain_weight_scope.variants": args}
