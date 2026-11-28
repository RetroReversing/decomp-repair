"""Try the independent coordinate pointer assignments in the opposite order.

A MIPS O1 function had two genuine address calculations. Assigning the second
pointer inside the existing one-shot scope before assigning the first reduced
its linked diagnostic by five points at each of two sites. The scope is
compiler-matching scaffolding; the pointers remain the original read addresses.
"""
import re

from .csource import _blank
from .integer_repair_support import edit, view
from .pointer_pair_repairs import qualified_types

FAMILY = 'coordinate_assignment_order'


def variants(source, name, header='', flags=None):
    flags = flags.split() if isinstance(flags, str) else list(flags or ())
    if '-mgp32' not in flags or any(x.startswith(('-D', '-include', '-imacros', '-Wp,', '-Xpreprocessor', '@', '-mgp64'))
                                    or (x.startswith('-mabi') and x not in ('-mabi=32', '-mabi=o32')) for x in flags):
        return []
    clean = _blank(source)
    context = clean + '\n' + _blank(header)
    if ({'u16', 'u32'} & qualified_types(context)
            or re.search(r'(?m)^\s*#\s*(?:include|if|ifdef|ifndef|elif|else|endif|undef)\b|\b(?:volatile|_Atomic|asm|__asm__)\b', clean)
            or re.search(r'(?m)^\s*#\s*(?:define\s+(?:u16|u32|__repair_coord_\w+)|include|import)\b', _blank(header))
            or re.search(r'(?m)^\s*#\s*define\s+(?:u16|u32|__repair_coord_\w+)\b', clean)):
        return []
    part = view(source, name)
    if not part:
        return []
    pattern = re.compile(
        r'\{\s*u32\s+(?P<off>__repair_coord_offset(?P<suffix>_\d+|))\s*,\s*'
        r'(?P<base>__repair_coord_base(?P=suffix))\s*;\s*u16\s*\*\s*'
        r'(?P<x>__repair_coord_x(?P=suffix))\s*,\s*\*\s*(?P<y>__repair_coord_y(?P=suffix))\s*;'
        r'\s*(?P=off)\s*=\s*\(u32\)[^;{}]+;\s*(?P=base)\s*=\s*\(u32\)\w+\s*;\s*'
        r'(?P<start>do\s*\{\s*(?P=x)\s*=\s*\(u16\s*\*\)\s*\(\s*(?P=off)\s*\+\s*(?P=base)\s*\)\s*;\s*\}'
        r'\s*while\s*\(\s*0\s*\)\s*;\s*(?P=y)\s*=\s*\(u16\s*\*\)\s*\(\s*(?P=base)\s*\+\s*(?P=off)\s*\)\s*;)')
    result = []
    for m in pattern.finditer(clean, part.opening, part.end):
        text = (f'do {{ {m["y"]} = (u16 *)({m["base"]} + {m["off"]}); }} while (0); '
                f'{m["x"]} = (u16 *)({m["off"]} + {m["base"]});')
        result.append((FAMILY, edit(source, [(m.start('start'), m.end('start'), text)])))
    return result[:6]


REPAIR = {'families': (FAMILY,), 'variants': variants, 'needs': ('source', 'name', 'header', 'flags'),
          'archs': ('mips',)}
