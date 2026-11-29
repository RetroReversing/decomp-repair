"""Generators for later_local_repairs: functions of 32-bit locals whose value is built (`x = a + b;`, `x += k;`, `x = get(a);`, shifts) and
used in a phase while other locals are defined and used only later, with branches, escapes and macros as decoys, an architecture, and
`evidence` (the compiler-line evidence dict, written in the wire form of tests/modgen/lifetime_donor_ranking.py)."""
import hashlib

from .lifetime_donor_ranking import Evidence

TYPES = ["s32", "u32", "int", "unsigned int", "s32", "u32", "s16", "u8"]


def pick(rng, items):
    return rng.choice(items)


def sha(text):
    return hashlib.sha256(text.encode()).hexdigest()


def stmt(rng, v, others, params, depth):
    pool = others + params
    r = rng.random()
    if r < .22:
        return f"{v} = {pick(rng, pool)} {pick(rng, ['+', '-', '&', '|', '^', '+', '+'])} {pick(rng, pool + ['1', '7', '0x10'])};"
    if r < .3:
        return f"{v} {pick(rng, ['+=', '-=', '|=', '+='])} {pick(rng, pool + ['3'])};"
    if r < .36:
        return f"{v} = {pick(rng, pool)} {pick(rng, ['<<', '>>'])} {pick(rng, ['1', '4', '31', '32', '8'])};"
    if r < .42:
        return f"{v} = get({pick(rng, pool)});"
    if r < .5:
        return f"{v} = {pick(rng, ['0', '5', 'k'])};"
    if r < .8:
        return f"{pick(rng, ['use', 'work', 'emit'])}({v});"
    if r < .88 and depth < 2:
        inner = " ".join(stmt(rng, pick(rng, others), others, params, depth + 1) for _ in range(rng.randint(1, 3)))
        return f"if ({pick(rng, params)}) {{ {inner} }}" + (f" else {{ step(); }}" if rng.random() < .3 else "")
    if r < .92:
        return pick(rng, [f"foo(&{v});", f"{v}++;", "x = sizeof(int);"])
    return "step();"


def definition(rng, v, params):
    r = rng.random()
    if r < .4:
        return f"{v} = {pick(rng, params)} {pick(rng, ['+', '-', '&', '|', '^', '+', '+'])} {pick(rng, params + ['1', '7', '0x10'])};"
    if r < .5:
        return f"{v} = {pick(rng, params)}; {v} {pick(rng, ['+=', '-=', '|=', '+='])} {pick(rng, params + ['3'])};"
    if r < .6:
        return f"{v} = {pick(rng, params)} {pick(rng, ['<<', '>>'])} {pick(rng, ['1', '4', '31', '32', '8'])};"
    if r < .75:
        return f"{v} = get({pick(rng, params)});"
    return f"{v} = {pick(rng, ['0', '5', 'k', 'a'])};"


def function(rng):
    names = rng.sample(["x", "y", "z", "w", "t"], rng.randint(2, 4))
    params = rng.sample(["a", "b", "k"], rng.randint(1, 3))
    decl = [f"{pick(rng, TYPES) if rng.random() < .3 else 'int'} {n};" for n in names]
    body = []
    for n in names:
        body.append(definition(rng, n, params))
        for _ in range(rng.randint(1, 3)):
            u = f"{pick(rng, ['use', 'work', 'emit'])}({n});"
            r = rng.random()
            if r < .2:
                u = f"if ({pick(rng, params)}) {{ {u} }}" + (" else { step(); }" if rng.random() < .3 else "")
            elif r < .25:
                u = pick(rng, [f"foo(&{n});", f"{n}++;", f"{n} = {n} + 1;"])
            body.append(u)
        if rng.random() < .6:
            body.append("step();")
    if rng.random() < .15:
        body.insert(rng.randint(0, len(body)), f"use({pick(rng, names)});")
    sig = ", ".join(f"{pick(rng, ['int', 's32', 'u32']) if rng.random() < .3 else 'int'} {p}" for p in params)
    return f"void f({sig}) {{\n" + "\n".join(decl) + "\n" + "\n".join(body) + "\n}\n"


HEADERS = ["typedef int s32;\ntypedef unsigned int u32;\ntypedef short s16;\ntypedef unsigned char u8;\nint get(int);\nvoid use(int);\n"] * 6 + [
    "typedef int s32;\ntypedef unsigned int u32;\nu32 get(u32);\n", "typedef int s32;\ntypedef unsigned int u32;\nextern s32 k;\nchar get(char);\n",
    "", "#define step() x++\n", "#define __repair_subtotal 1\n", "typedef int s32;\ntypedef unsigned int u32;\ns32 get(s32 v);\n#define use(v) q(v)\n"]
ARCHES = ["mips"] * 6 + ["ppc", "x86", "arm", "thumb", None, "z80"]


def make_evidence(rng, src, header):
    lines = src.count("\n") + 1
    values = []
    for line in range(1, lines + 1):
        if rng.random() < .5:
            values.append({"source_lines": [line], "calls_crossed": rng.choice([0, 1, 2]),
                           "allocation_rank": rng.choice([0, 1, 2, 5, None])})
            if rng.random() < .05:
                values.append(dict(values[-1]))
    trace = {"source_sha256": sha(src) if rng.random() < .9 else "0" * 64, "header_sha256": sha(header) if rng.random() < .95 else "ab",
             "values": values}
    allocation = {} if rng.random() < .6 else {"values": values, "truncated": rng.random() < .05}
    return Evidence({"value_trace": trace, "allocation": allocation})


def args(rng):
    src = function(rng)
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    header = pick(rng, HEADERS)
    evidence = make_evidence(rng, src, header) if rng.random() < .45 else None
    return [src, "f" if rng.random() < .97 else "g", header, pick(rng, ARCHES), evidence]


FUNCTIONS = {"later_local_repairs.variants": args}
