"""Generators for repair_localisation (tests/module_diff.py). The Python takes dict mappings; the wrappers build them from
(available, lines, registers) as the Rust dispatch spells them."""
import hashlib
import random
from decomprepair import repair_localisation as rl

FAMILIES = ["narrow_call_destination", "address_or_literal", "scan_load_capture", "dead_copy_source", "other", "regional_load_reuse"]
STMTS = ["    x = foo(1);", "    y = 2;", "    bar(a, b);", "    D_80001000 = 0x10;", "    if (a) {", "    }", "    l1:", "    z = a + 1;",
         "#define Q 1", "    /* c; */", "    w = (s32) func_8000(3);", "    return;"]


def source(rng):
    n = rng.randint(1, 12)
    return "\n".join(rng.choice(STMTS) for _ in range(n)) + rng.choice(["", "\n", "\r\n"])


def edit(rng, src):
    ls = src.splitlines(True)
    if not ls:
        return src + "    k = 1;\n"
    for _ in range(rng.randint(1, 4)):
        i = rng.randrange(len(ls))
        op = rng.random()
        if op < .6:
            ls[i] = rng.choice(["    q = (u8) foo(2);\n", "    r = 3;\n", "    t = 0x20;\n", "    u = 1;\n", "    v = 2\n"])
        elif op < .8:
            ls.insert(i, "    s = 9;\n")
        elif len(ls) > 1:
            del ls[i]
    return "".join(ls)


def evidence_parts(rng, src):
    sha = hashlib.sha256(src.encode()).hexdigest() if rng.random() < .93 else rng.choice(["none", "0" * 64])
    nl = max(1, len(src.splitlines()))
    ls = [rng.randint(-1, nl + 2) for _ in range(rng.randint(0, 5))]
    return (sha if sha != "none" else None), rng.random() < .93, ls


def tagged(rng, src):
    out = []
    for _ in range(rng.randint(0, 7)):
        out.append([rng.choice(FAMILIES), edit(rng, src) if rng.random() < .9 else src])
    if out and rng.random() < .2:
        out.append(list(out[0]))
    return out


def ev(sha, available, ls):
    return None if sha is None and rng_none() else {"source_sha256": sha, "mapping": {"available": available, "lines": [{"line": l} for l in ls]}}


def rng_none():
    return False


def mk(sha, available, ls):
    e = {"mapping": {"available": available, "lines": [{"line": l} for l in ls]}}
    if sha is not None:
        e["source_sha256"] = sha
    return e


def g_lines(rng):
    s = source(rng)
    sha, av, ls = evidence_parts(rng, s)
    return [s, sha, av, ls]


def g_prop(rng):
    s = source(rng)
    sha, av, ls = evidence_parts(rng, s)
    return [s, tagged(rng, s), sha, av, ls]


def g_changed(rng):
    s = source(rng)
    return [s, rng.choice([s, edit(rng, s), edit(rng, s), rng.choice(["", "x"])])]


def regs(rng):
    if rng.random() < .3:
        return None
    keys = rng.sample(["0", "1", "12", "7", "x", "01", "", "3", "001"], rng.randint(0, 5))  # a dict's keys are distinct
    return [[k, rng.choice(["$v0", "a0", "f12"])] for k in keys]


def g_bind(rng):
    s = source(rng)
    return [s, rng.random() < .8, [rng.randint(-2, 20) for _ in range(rng.randint(0, 5))], regs(rng)]


def g_rebase(rng):
    s = source(rng)
    ls = s.splitlines(True)
    ex = "".join(ls[rng.randint(0, len(ls)):][:rng.randint(0, 3)]) if rng.random() < .8 else rng.choice(["", "zz", s])
    if rng.random() < .15:
        s = s + ex
    return [s, ex, rng.random() < .8, [rng.randint(0, 20) for _ in range(rng.randint(0, 5))], regs(rng)]


def _out(r):
    if r is None:
        return None
    m = r["mapping"]
    sr = m.get("scalar_registers")
    return (r["source_sha256"], m["available"], [e["line"] for e in m["lines"]], None if sr is None else [(k, v) for k, v in sr.items()])


def _map(av, ls, rg):
    m = {"available": av, "lines": [{"line": l} for l in ls]}
    if rg is not None:
        m["scalar_registers"] = {k: v for k, v in rg}
    return m


WRAPPERS = {
    "repair_localisation.lines": lambda s, sha, av, ls: sorted(rl.lines(s, mk(sha, av, ls))),
    "repair_localisation.proposals": lambda s, t, sha, av, ls: [tuple(x) for x in rl.proposals(s, [tuple(x) for x in t], mk(sha, av, ls))],
    "repair_localisation.order": lambda s, t, sha, av, ls: [tuple(x) for x in rl.order(s, [tuple(x) for x in t], mk(sha, av, ls))],
    "repair_localisation.changed_lines": lambda s, c: sorted(rl.changed_lines(s, c)),
    "repair_localisation.bind": lambda s, av, ls, rg: _out(rl.bind(s, _map(av, ls, rg))),
    "repair_localisation.rebase": lambda s, ex, av, ls, rg: _out(rl.rebase(s, ex, _map(av, ls, rg))),
}

FUNCTIONS = {"repair_localisation.lines": g_lines, "repair_localisation.proposals": g_prop, "repair_localisation.order": g_prop,
             "repair_localisation.changed_lines": g_changed, "repair_localisation.bind": g_bind, "repair_localisation.rebase": g_rebase}
