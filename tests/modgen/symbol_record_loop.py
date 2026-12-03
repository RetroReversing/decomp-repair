"""Generators for symbol_record_loop: byte-array symbols walked with a hand-stepped offset in a loop."""
from . import common

NAMES = ["setup", "func_80001000", "f"]
KINDS = ["s32", "s32", "u32", "s16", "u8", "f32", "int", "u16", "char"]
SIZES = {"s8": 1, "u8": 1, "char": 1, "s16": 2, "u16": 2, "s32": 4, "u32": 4, "int": 4, "f32": 4}


def source(rng, name):
    n_off = rng.choice([1, 1, 2])
    base = rng.choice([0x8000A000, 0x8000A010, 0x8000B100])
    decls, loop, pre = [], [], []
    syms = []
    for k in range(n_off):
        size = rng.choice([0x58, 0x58, 0x18, 0x184, 0x10, 0x20, 0x1])
        base_k = base + k * 0x2000
        offsets = rng.sample(range(0, min(size, 0x60), 4), min(rng.choice([1, 2, 3, 4]), len(range(0, min(size, 0x60), 4)))) or [0]
        off = "off" if k == 0 else "far"
        for o in offsets:
            kind = rng.choice(KINDS)
            if SIZES[kind] > 4:
                kind = "s32"
            addr = base_k + o + rng.choice([0, 0, 0, 0x10])
            pref = rng.choice(["D", "D", "func"])
            sym = f"{pref}_{addr:08X}"
            if sym in syms:
                continue
            syms.append(sym)
            decls.append(f"extern char {sym}[];" if rng.random() < 0.93 else f"extern int {sym}[];")
            val = rng.choice(["0", "2", "size", "(s32) func_80001000"])
            form = rng.choice([f"*(({kind} *) ({sym} + {off})) = {val};", f"*(({kind} *) ({sym} + {off})) = {val};",
                               f"*({kind} *) ({sym} + {off}) = {val};", f"x = *(({kind} *) ({sym} + {off}));"])
            if rng.random() < 0.15:
                form = f"do {{ {form} }} while (0);"
            loop.append("    " + form)
        loop.append(f"    {off} += {rng.choice([hex(size), str(size), hex(size), '1'])};")
        pre.append(f"  {off} = 0;")
    diff = rng.random() < 0.6
    lines = decls + ["extern char func_80001000[];"]
    if rng.random() < 0.9 and not any("func_80001000[]" in d for d in decls):
        pass
    lines = list(dict.fromkeys(lines))
    if rng.random() < 0.8:
        lines = lines + []
    body = [f"void {name}(void)", "{", "  u32 i;", "  s32 x;", "  s32 off;"]
    if n_off > 1:
        body.append("  s32 far;")
    body.append("  s32 size;")
    body += pre
    if diff:
        n = rng.choice(["0xD0", "208", "0x20", "0x10"])
        body.append(f"  size = ((s32) (func_80001000 + {n})) - ((s32) func_80001000);")
    else:
        body.append("  size = 4;")
    if rng.random() < 0.1:
        body[-1] = "  size = 4; i = 0;"
    counter = rng.choice(["i++", "++i", "i += 1"])
    if rng.random() < 0.15:
        body += ["  i = 0;", "  while (i < 2) {"] + loop + ["    i++;", "  }"]
    else:
        body += [f"  for (i = 0; i < 2; {counter}) {{"] + loop + ["  }"]
    if rng.random() < 0.4:
        body += ["  if (off) {", "    start(D_8000D000);", "  } else {", "    start(D_8000D000);", "    if (1) { }", "  }"]
    if rng.random() < 0.08:
        body.append("  " + common.c_text(rng, 3).replace("\n", " "))
    body.append("}")
    return "\n".join(lines + [""] + body) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.95 else "other"
    return [source(rng, fn), name] + ([] if rng.random() < 0.8 else [""])


FUNCTIONS = {"symbol_record_loop.variants": args}
