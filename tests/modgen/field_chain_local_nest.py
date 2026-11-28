"""Generators for field_chain_local_nest (tests/module_diff.py): a flag word read into a local, then tested in an `&&` chain, mutated."""
from .common import mutate

FIELD = "*((s32 *) (((char *) arg0) + 0x24))"
TAIL = f'''void f(void *arg0)
{{
  s32 t;
  t = {FIELD};
  *((s32 *) (((char *) arg0) + 0xA4)) = *((s32 *) (((char *) arg0) + 0xA4)) + step;
  if (((({FIELD}) & 4) && (!(t & 0x40000000))) && (({FIELD}) & 8))
  {{
    {FIELD} = (s32) (({FIELD}) & (~4));
    *((s32 *) (((char *) arg0) + 0x9C)) = 0;
  }}
}}
'''
EDITS = [
    ("+ 0xA4)) = *((s32 *) (((char *) arg0) + 0xA4)) + step;", "+ 0x24)) = 0;"), ("  if ((((", "  g();\n  if (((("), ("  }\n}", "  } else {\n    h();\n  }\n}"),
    ("& 4) && (!", "& 4) && (!"), (" && (!(t & 0x40000000))", ""), (" && (!(t & 0x40000000))", " && (!(t & 0x40000000)) && x && y"), ("(s32 *)", "(u32 *)"),
    ("(s32 *)", "(int *)"), ("(s32 *)", "(s16 *)"), ("t = ", "u = "), ("  s32 t;\n", "  s32 t;\n  t = 1;\n"), ("0x24", "36"), ("& 8)", "& 8) && (t & 1)"),
    ("    *((s32 *) (((char *) arg0) + 0x9C)) = 0;\n", "    *((s32 *) (((char *) arg0) + 0x24)) = 0;\n    *((s32 *) (((char *) arg0) + 0x9C)) = 0;\n"),
    ("(s32) ((", "(s32) (("), ("  {\n    *((s32", "  {\n    t = 3;\n    *((s32"), ("(~4));", "(~4)) | 1;"), ("= (s32) ((", "== (s32) (("),
    ("  if (", "  while (1) if ("), ("  }\n}", "  }\n  else { }\n}"), ("char *", "u8 *"), ("arg0)", "arg1)"),
]


def args(rng):
    src = mutate(rng, TAIL, EDITS)
    return [src, rng.choice(["f"] * 15 + ["g"]), rng.choice(["", ""])]


FUNCTIONS = {"field_chain_local_nest.variants": args}
