"""Generators for scalar_storage_reuse: functions of initialised integer locals with disjoint lifetimes (s32/u32/s16/u8/int mixes), plus
decoys (address-taken locals, loops, sizeof, compound writes, macros) and `locations` evidence (a matching or stale source hash, mapped
lines, scalar registers). The Python takes the evidence dict; the wrapper builds it from [sha, available, lines, registers]."""
import hashlib

from decomprepair import scalar_storage_reuse as _m

TYPES = ["s32", "u32", "int", "s16", "u8", "unsigned int", "s32", "u32", "s32"]


def pick(rng, items):
    return rng.choice(items)


def function(rng):
    names = rng.sample(["a", "b", "c", "d", "e"], rng.randint(2, 4))
    tys = {n: pick(rng, TYPES) for n in names}
    out = [f"{tys[n]} {n};" for n in names]
    if rng.random() < .1:
        out[0] = out[0] + f" {tys[names[0]]} {names[0]}x;"
    body = []
    for n in names:
        phase = []
        r = rng.random()
        rhs = pick(rng, ["p + 1", "k", "g()", "7", "k * 2", "p - 3", "(s16) k"])
        phase.append(f"{n} = {rhs};")
        if rng.random() < .1:
            phase.append(f"{n} += 1;")
        for _ in range(rng.randint(1, 3)):
            phase.append(pick(rng, [f"use({n});", f"work({n}, k);", f"q = {n} + 1;", f"call({n});", f"if ({n}) {{ step(); }}"]))
        if rng.random() < .08:
            phase.append(pick(rng, [f"foo(&{n});", f"x = sizeof({n});", f"{n}++;", f"while ({n}) {{ {n} = {n} - 1; }}"]))
        body.extend(phase)
        if rng.random() < .3:
            body.append("step();")
    if rng.random() < .15 and len(names) > 1:
        body.insert(rng.randint(0, len(body)), f"use({names[0]});")
    params = pick(rng, ["int k", "int k, int p", "int k, s32 *p", "int k, int p, int q"])
    if "int q" not in params:
        out.append("int q;")
    if "p" not in params:
        out.append("int p;")
    return f"void f({params}) {{\n" + "\n".join(out) + "\n" + "\n".join(body) + "\n}\n"


HEADERS = ["typedef unsigned int u32;\ntypedef int s32;\ntypedef short s16;\ntypedef unsigned char u8;\n"] * 8 + [
    "", "#define a 1\n", "#define K a\n", "typedef long s32;\n", "#define work(x, y) step2()\n"]
ARCHES = ["mips"] * 5 + ["ppc", "x86", "arm", "thumb", None, "z80"]


def args(rng):
    src = function(rng)
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    r = rng.random()
    nlines = src.count("\n") + 1
    if r < .5:
        evidence = [None, None, None, None]
    else:
        sha = hashlib.sha256(src.encode()).hexdigest() if rng.random() < .85 else "0" * 64
        lines = [rng.randint(0, nlines + 2) for _ in range(rng.randint(0, 6))]
        regs = None
        if rng.random() < .6:
            regs = [[str(rng.randint(1, nlines)), pick(rng, ["$s0", "$s1", "$v0"])] for _ in range(rng.randint(0, 6))]
            seen, out = set(), []
            for k, v in regs:
                if k not in seen:
                    seen.add(k)
                    out.append([k, v])
            regs = out
        evidence = [sha, rng.random() < .85, lines, regs]
    return [src, "f" if rng.random() < .97 else "g", pick(rng, HEADERS), pick(rng, ARCHES)] + evidence


def _variants(source, name, header, arch, sha, available, lines, registers):
    if sha is None:
        locations = None
    else:
        mapping = {"available": available, "lines": [{"line": n} for n in lines]}
        if registers is not None:
            mapping["scalar_registers"] = {k: v for k, v in registers}
        locations = {"source_sha256": sha, "mapping": mapping}
    return _m.variants(source, name, header, arch, locations)


WRAPPERS = {"scalar_storage_reuse.variants": _variants}
FUNCTIONS = {"scalar_storage_reuse.variants": args}
