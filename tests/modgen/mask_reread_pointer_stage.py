"""Generators for mask_reread_pointer_stage (tests/module_diff.py): m2c triangle-loop heads testing a cell mask twice."""
from . import common

LOADS = ["cells(idx, mesh)", "cells(idx, mesh)", "mesh->cellMasks[j]", "mesh->cellMasks[j]", "*(s32 *) (mesh + 0x1C)", "g_masks[idx]", "x & 3", "f(mask)", "idx * 2"]
SECONDS = ["hi_test(hi, mask)", "(hi & mask)", "(mask & hi)", "hi_test(mask, hi)", "hi_test(hi, mask)", "(hi & mask)", "hi & mask", "other(hi, mask)", "(hi & mask2)", "(mask & mask)", "g(a, b)", "(a & mask) || c"]


def head(rng, mask="mask", p="tri", first=True):
    load = rng.choice(LOADS)
    base = rng.choice(["*(s32 *) (mesh + 0x3C)", "mesh->tris", "base", "(char *) q"])
    off = rng.choice(["idx * 6", "j * 3", "k", "idx * 6", "j * 3", "tri + 1"])
    sec = rng.choice(SECONDS).replace("mask", mask)
    a = rng.choice(["lo", "lo", "lo", "lo", "idx", mask, "p2"])
    ld = f"{mask} = {load};"
    pt = f"{p} = ({base}) + ({off});"
    parts = [ld, pt] if first else [pt, ld]
    return rng.choice([" ", "\n    ", "\n"]).join(parts) + rng.choice([" ", "\n    "]) + f"if (({a} & {mask}) && {sec}) {{"


def variants(rng):
    chunks = []
    n = rng.choice([1, 1, 2, 3])
    for k in range(n):
        mask = ["mask", "m2", "m3"][k]
        chunks.append("    idx = i & 0xFFFF;\n    " + head(rng, mask, rng.choice(["tri", "tri", "idx"]), rng.random() < .65) + "\n        work(" + rng.choice(["tri", mask, "idx"]) + ");\n    }")
    if rng.random() < .3:
        chunks.append("    " + rng.choice(["mask = 1;", "x = mask;", "s32 mask;", "unsigned int mask;", "f(mask);"]))
    if rng.random() < .2:
        chunks.append(common.c_text(rng, 5))
    rng.shuffle(chunks)
    src = "void func_80001000(Mesh *mesh) {\n    s32 mask;\n" + "\n".join(chunks) + "\n}\n"
    if rng.random() < .1:
        src = "int pre;\n" + src
    return [src, rng.choice(["func_80001000"] * 9 + ["zz"])]


FUNCTIONS = {"mask_reread_pointer_stage.variants": variants}
