"""Generators for local_store_group_swap (tests/module_diff.py): runs of one-line stores to two local arrays/structs, with
pointers, address-taken locals, calls, compound assignments and reads across groups mixed in."""
import random


def stores(rng, base, n, indent, kind):
    out = []
    for i in range(n):
        k = rng.random()
        v = rng.choice(["0x80000001", "0x7FFFFFFF", "0", "k", "a + 1", "foo(1)", "x->y"])
        if kind == "array":
            lhs = f"{base}[{i}]"
        elif kind == "field":
            lhs = f"{base}.f{i}"
        else:
            lhs = base
        if k < .06:
            out.append(f"{indent}{lhs} += {v};")
        elif k < .1:
            out.append(f"{indent}{lhs}++;")
        elif k < .14:
            out.append(f"{indent}{lhs} == {v};")
        else:
            out.append(f"{indent}{lhs} = {v};")
    return out


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    indent = rng.choice(["    ", "  ", "\t"])
    bases = ["min", "max", "lo", "p"]
    decls = []
    kinds = {}
    for b in bases:
        kinds[b] = rng.choice(["array", "array", "field", "scalar"])
        if b == "p":
            decls.append(f"{indent}s32 *p;")
        elif kinds[b] == "array":
            decls.append(f"{indent}s32 {b}[3];")
        elif kinds[b] == "field":
            decls.append(f"{indent}Box {b};")
        else:
            decls.append(f"{indent}s32 {b};")
    if rng.random() < .1:
        decls.append(f"{indent}s32 min[2];")
    if rng.random() < .08:
        decls = [d.replace("s32", "volatile s32", 1) for d in decls]
    lines = []
    for _ in range(rng.randint(1, 4)):
        order = rng.sample(bases, rng.randint(2, 3))
        for b in order:
            lines += stores(rng, b, rng.randint(1, 3), indent, kinds[b] if b != "p" else "scalar")
            if rng.random() < .15:
                lines.append(f"{indent}{rng.choice(['x', 'min[1]', 'max[0]'])} = {rng.choice(['min[0]', 'max[2]', 'lo'])};")
        if rng.random() < .3:
            lines.append(f"{indent}for (i = 0; i < n; i++) {{ out[i] = 1; }}")
    if rng.random() < .1:
        lines.append(f"{indent}g(&{rng.choice(bases)});")
    if rng.random() < .1:
        lines.append(f"{indent}h({rng.choice(bases)});")
    src = f"void {name}(s32 n)\n{{\n" + "\n".join(decls) + "\n" + "\n".join(lines) + "\n}\n"
    return [src, name if rng.random() < .95 else "g"]


FUNCTIONS = {"local_store_group_swap.variants": args}
