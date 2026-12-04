"""Generators for loop_chain_cache (tests/module_diff.py): the module's own walker mutated by text edits (a second chain, other
offsets and pointers, an assignment to the pointer in the body, directives, a missing guard, nested guards, no body use)."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402

SOURCE = test_constants("loop_chain_cache")["SOURCE"]
CHAIN = "*((s32 **) (((char *) arg1) + 0x24))"
EDITS = [("0x24", "0x28"), ("0x24", "36"), ("arg1", "rec"), ("(s32 **)", "(unsigned char **)"), ("(s32 **)", "(Foo * **)"),
         ("i += 1;", "arg1 = 0;"), ("i += 1;", "arg1 += 4;"), ("i += 1;", "arg1 == 3;"), ("s32 off;", "s32 off;\n    s32 __repair_chain_arg1_0x24;"),
         ("    if (inline_fn", "    if (flag && inline_fn"), ("    if (inline_fn(*((u16 *) (((char *) (" + CHAIN + ")) + 4))) > 0) {", "    {"),
         ("done(rec);", "asm(\"nop\");"), ("off = 0;", "#if 1\n        off = 0;"), ("off += 12;", "off += 12; visit(1, 2);"),
         ("i = 0;", "i = 0;\n    if (x) {"), ("done(rec);", "done(rec); }"), ("        } while", "        } while (i) ; do { visit(rec, rec); } while"),
         ("visit(", "other("), ("do {", "do{"), ("} while (i <", "}while(i<"), ("void *arg1", "volatile void *arg1"), ("i = 0;", "i = 0;\n    if (inline_fn(" + CHAIN + ")) {\n    }")]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, rounds=(0, 1, 1, 2, 2, 3)), rng.choice(["walk"] * 14 + ["nope"])]


FUNCTIONS = {"loop_chain_cache.variants": args}
