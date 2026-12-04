"""Differential test of Rust module twins whose Python API is not plain str -> value functions (a class, dict and bytes
arguments, dict answers): symbols (SymbolTable), mips_callback_flow.trace, mips_stack.layout / repair_layout.
Run: cargo build --release in rust/, then  python tests/module_diff_stateful.py [cases] [name-substring]
Each case is encoded in the spellings of rust/src/modules/fmt.rs (a dict answer is `{key=value,...}` in insertion order)
and sent to the same `moddiff` runner as tests/module_diff.py; the Python answer is built here. `ni` is accepted and counted."""
import random
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "src"))
RUNNER = ROOT / "rust" / "target" / "release" / "moddiff"


def hexs(s):
    return ".".join(f"{ord(c):x}" for c in s) or "-"


def enc(a):
    if a is None:
        return "none"
    if isinstance(a, bool):
        return "1" if a else "0"
    if isinstance(a, int):
        return str(a)
    if isinstance(a, str):
        return hexs(a)
    if isinstance(a, (list, tuple)):
        return "[" + ",".join(enc(x) for x in a) + "]"
    raise TypeError(a)


def fmt(v, top=True):
    if v is None:
        return "none"
    if isinstance(v, bool):
        return f"b:{int(v)}"
    if isinstance(v, int):
        return f"i:{v}" if top else str(v)
    if isinstance(v, str):
        return "s:" + hexs(v)
    if isinstance(v, list):
        return "[" + ",".join(fmt(x, False) for x in v) + "]"
    if isinstance(v, tuple):
        return "(" + ",".join(fmt(x, False) for x in v) + ")"
    if isinstance(v, (set, frozenset)):
        return fmt(sorted(v), top)
    if isinstance(v, dict):
        return "{" + ",".join(f"{fmt(k, False)}={fmt(x, False)}" for k, x in v.items()) + "}"
    raise TypeError(v)


# ------------------------------------------------------------------------------------------------ symbols
def symbols_gen(rng):
    pool = [0x80000000 + 0x10 * i for i in range(10)] + [0xB0069D8, 0, 0x1234, 1 << 36, -5]
    autos = ["func_80000010", "D_B0069D8", "D_0", "jtbl_80000020", "sub_1", "func_80000030_overlay_001", "loc_12_ovl_12",
             "func_80000010\n", "D_123456789", "bss_FF_ovl_1", "L_zz", "unk_ab", "D_80000010 "]
    customs = ["main", "my_func", "_x", "9bad", ".L123", ".Lfoo.bar$1", "a.b", "", "é", "foo bar"]
    names = autos + customs

    def sym():
        return [rng.choice(names), rng.choice(pool), rng.choice([0, 4, 0x20, 0x100, -4, 0x10]), rng.choice(["data", "func", "string", "jtbl", "bss"])]
    init = [sym() for _ in range(rng.randint(0, 6))]
    ops = []
    for _ in range(rng.randint(1, 14)):
        t = rng.randint(0, 1)
        c = rng.choice([0, 0, 1, 2, 3, 3, 4, 4, 5, 6, 6, 7, 8, 9, 10, 11, 12, 13, 14])
        addr = rng.choice(pool + [x + rng.randint(1, 0x30) for x in pool])
        name = rng.choice(names)
        if c == 0:
            ops.append([0, t, *sym(), int(rng.random() < .7), int(rng.random() < .3)])
        elif c == 1:
            ops.append([1, t, *sym()])
        elif c == 2:
            old = rng.choice([s[0] for s in init] or names) if rng.random() < .8 else name
            ops.append([2, t, old, rng.choice(names)])
        elif c in (3, 12):
            ops.append([c, t, name])
        elif c in (4, 5, 6, 13):
            ops.append([c, t, addr])
        elif c == 7:
            ops.append([7, t, 1 - t])
        elif c in (9, 10, 11):
            ops.append([c, name])
        else:
            ops.append([c, t])
    return [init, ops]


def symbols_py(init, ops):
    from decomprepair.symbols import ASM_LOCAL, AUTO_NAME, IDENT, Symbol, SymbolTable
    tables = [SymbolTable([Symbol(*x) for x in init]), SymbolTable([Symbol(*x) for x in init])]
    out = []

    def sym(s):
        return None if s is None else (s.name, s.address, s.size, s.kind)
    for op in ops:
        c = op[0]
        if c in (9, 10, 11):
            if c == 9:
                m = AUTO_NAME.match(op[1])
                out.append(fmt(int(m.group(1), 16) if m else None, False))
            else:
                out.append(fmt(bool((IDENT if c == 10 else ASM_LOCAL).match(op[1]))))
            continue
        t = tables[op[1]]
        if c == 0:
            t.add(Symbol(*op[2:6]), reindex=bool(op[6]), alias=bool(op[7]))
            out.append("none")
        elif c == 1:
            t.alias(Symbol(*op[2:6]))
            out.append("none")
        elif c == 2:
            try:
                out.append(fmt(sym(t.rename(op[2], op[3])), False))
            except KeyError:
                out.append("raise")
        elif c == 3:
            out.append(fmt(t.resolve(op[2]), False))
        elif c == 4:
            out.append(fmt(t.name_at(op[2]), False))
        elif c == 5:
            out.append(fmt(t.next_after(op[2]), False))
        elif c == 6:
            out.append(fmt(t.label(op[2])))
        elif c == 7:
            tables[op[2]] = t.copy()
            out.append("none")
        elif c == 8:
            t.reindex_symbols()
            out.append("none")
        elif c == 12:
            out.append(fmt(sym(t.by_name.get(op[2])), False))
        elif c == 13:
            out.append(fmt(sym(t.by_addr.get(op[2])), False))
        elif c == 14:
            out.append(fmt(t.starts, False))
    return "[" + ",".join(out) + "]"


# ------------------------------------------------------------------------------------------------ mips_stack
def stack_gen(rng):
    sys.path.insert(0, str(ROOT / "tests"))
    from modgen.mips_stack import rows
    return [rows(rng)]


def stack_py(name):
    def run(rows):
        from decomprepair import mips_stack
        return fmt(getattr(mips_stack, name)(rows))
    return run


# ------------------------------------------------------------------------------------------------ mips_callback_flow
def _i(op, rs, rt, imm):
    return (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xffff)


def _r(rs, rt, rd, sh, f):
    return (rs << 21) | (rt << 16) | (rd << 11) | (sh << 6) | f


def callback_words(rng):
    regs = [2, 3, 4, 8, 9, 16, 29, 31]
    reg = lambda: rng.choice(regs)  # noqa: E731
    out = []
    for _ in range(rng.randint(1, 5)):
        k = rng.random()
        r1, r2 = reg(), reg()
        if k < .3:    # a loaded callback: lui, lw, lw, jalr
            out += [_i(15, 0, r1, rng.choice([0x8000, 0x8001, 0x1234])), _i(35, r1, r1, rng.choice([0, 4, 0x10, -4])),
                    _i(35, r1, r2, rng.choice([0, 8]))]
            if rng.random() < .4:  # a register copy of the loaded value
                r3 = reg()
                out.append(_r(r2, 0, r3, 0, 33))
                r2 = r3
            out += [_r(r2, 0, rng.choice([31, 31, 31, 0, 5]), 0, 9), 0]
        elif k < .5:  # stack spill/restore of a loaded pointer
            off = rng.choice([0x10, 0x14, 0x18])
            out += [_i(9, 29, 29, -0x20), _i(35, r1, r2, 0x20), _i(43, 29, r2, off), _i(35, 29, r1, rng.choice([off, off, 0x1c])),
                    _r(r1, 0, 31, 0, 9), 0, _i(9, 29, 29, 0x20)]
        elif k < .65:  # branches (conditional, likely, link) with delay slots
            op = rng.choice([4, 5, 6, 7, 20, 21, 22, 23, 1, 17])
            word = _i(op, rng.choice([8, r1]), rng.choice([r2, 0, 1, 16, 17, 2]), rng.randint(-3, 6))
            out += [word, rng.choice([0, _i(9, r1, r1, 4), _i(35, r1, r2, 0)])]
        elif k < .75:
            out += [(rng.choice([2, 3]) << 26) | rng.randint(0, 40), 0]
        elif k < .85:
            out += [_r(r1, r2, rng.choice(regs), 0, rng.choice([33, 35, 37])), _r(0, r1, r2, rng.randint(0, 4), 0), _i(13, r1, r2, rng.randint(0, 0xffff)),
                    _i(9, r1, r2, rng.randint(-300, 300))]
        elif k < .9:
            out += [_r(rng.choice([31, r1]), 0, 0, 0, 8), 0]
        else:
            out += [rng.getrandbits(32) for _ in range(rng.randint(1, 3))]
    return out


def callback_gen(rng):
    words = callback_words(rng)
    order = rng.choice(["big", "little"])
    image = b"".join(w.to_bytes(4, order) for w in words)
    if rng.random() < .1:
        image += bytes(rng.randrange(256) for _ in range(rng.randint(1, 3)))
    functions = []
    at = 0
    for n in range(rng.randint(1, 3)):
        rom = at if rng.random() < .9 else rng.randint(0, len(image) + 8)
        size = rng.choice([len(image) - rom, 16, 40, 1000, 6, 0]) if rng.random() < .9 else rng.randint(-8, 64)
        functions.append([rng.choice(["fa", "fb", "é"]), rom, size, rng.choice([0x80000000, 0x80001000, 0x0, 0x00400000]) + rom,
                          int(rng.random() < .1)])
        at += max(8, rng.randrange(8, 64, 4)) if rng.random() < .5 else 0
    if rng.random() < .03:
        functions[0][1] = -4
    return [list(image), functions, order, rng.choice([1000, 1000, 1000, 3, 5, 12, 0, 40]), rng.choice([100, 100, 1, 2, 0, 3])]


def callback_py(image, functions, order, max_words, max_calls):
    from decomprepair import mips_callback_flow
    fns = [{"name": f[0], "rom": f[1], "size": f[2], "vram": f[3], **({"handwritten": True} if f[4] else {})} for f in functions]
    return fmt(mips_callback_flow.trace(bytes(image), fns, order, max_words, max_calls))


CASES = {"symbols.run": (symbols_gen, symbols_py), "mips_stack.layout": (stack_gen, stack_py("layout")),
         "mips_stack.repair_layout": (stack_gen, stack_py("repair_layout")),
         "mips_callback_flow.trace": (callback_gen, callback_py)}


sys.path.insert(0, str(Path(__file__).resolve().parent))
import golden_dump  # noqa: E402  (with GOLDEN_OUT set, keeps agreeing cases for the pure-Rust tests)


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 2000
    only = sys.argv[2] if len(sys.argv) > 2 else ""
    rng = random.Random(3)
    bad = 0
    for name, (gen, py) in sorted(CASES.items()):
        if only not in name:
            continue
        cases = [gen(rng) for _ in range(count)]
        lines = "".join(name + "".join("\t" + enc(a) for a in c) + "\n" for c in cases)
        got = subprocess.run([RUNNER], input=lines, capture_output=True, text=True, timeout=900)
        if got.returncode:
            print(name, "runner failed:", got.stderr[-300:])
            bad += 1
            continue
        wrong = left = 0
        for c, a, line in zip(cases, got.stdout.split("\n"), lines.split("\n")):
            if a == "ni":
                left += 1
                try:
                    py(*c)
                except Exception:
                    golden_dump.offer("stateful", name, name.split(".")[0], line, "ni", "raises")
                continue
            try:
                want = py(*c)
            except Exception as exc:
                want = "raises " + type(exc).__name__
            if want != a:
                wrong += 1
                if wrong <= 3:
                    print(f"  {name}{tuple(c)!r}:\n   python {want}\n   rust   {a}")
            else:
                golden_dump.offer("stateful", name, name.split(".")[0], line, a, "fire" if golden_dump.firing(a) else "idle")
        print(f"{name}: {count - wrong - left}/{count - left} agree ({left} left to Python)")
        bad += bool(wrong)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
