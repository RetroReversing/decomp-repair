"""Generators for pointer_run_helper (tests/module_diff.py): the sound-note source of tests/test_pointer_run_helper.py, mutated."""
from . import common

SOURCE = common.test_constants("pointer_run_helper")["SOURCE"]

EDITS = [("&cp->envs[cp->index]", "lookup(cp)"), ("&cp->envs[cp->index]", "&cp->envs[cp->index++]"), ("&cp->envs[cp->index]", "cp->env"),
         ("&cp->envs[cp->index]", "env + 1"), ("&cp->envs[cp->index]", "&cp->envs[sizeof(Env)]"), ("    tick(cp);", "    tick(cp);\n    cp->vol = env->vol;"),
         ("cp->note = note;", "rate = cp->index;\n        cp->note = rate;"), ("cp->note = note;", "cp->note = rate;"), ("u8 rate;", "u8 rate;\n    s32 extra;"),
         ("cp->calc += rate;", "cp->calc += rate;\n        cp->vol += env->speed;"), ("cp->calc += rate;", "env = &cp->envs[0];\n        cp->calc += env->vol;"),
         ("cp->calc = 0x400 / rate;", "cp->calc = 0x400 / rate;\n        goto done;"), ("cp->calc = 0x400 / rate;", "return;"),
         ("rate = env->speed;", "rate = env->speed;\n        env->vol = 0;"), ("Env *env;", "Env *env, *env2;"), ("Env *env;", "Env env;"), ("Env *env;", "Env *\n    env;"),
         ("void play(Chan *cp)", "void play(Chan *cp, s32 k)"), ("void play", "static void play"), ("cp->speed = rate;", "cp->speed = rate;\n        rate = 3;\n        cp->vol = rate;"),
         ("u8 rate;", "u8 rate;\n    u8 *rp;"), ("cp->speed = rate;", "rp = &rate;\n        cp->speed = *rp;"), ("env->speed", "env->speed /* c */"), ("note = cp->note;", "note = cp->note;\n    env = 0;"),
         ("        if (rate == 0)\n            rate = 1;\n", ""), ("        cp->vol = env->vol;\n", ""), ("rate", "rate2"), ("Env", "Rec")]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["play"] * 15 + ["other"])]


FUNCTIONS = {"pointer_run_helper.variants": args}
