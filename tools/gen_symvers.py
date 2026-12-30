#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-only
"""Generate Kbuild Module.symvers from Android GKI ABI metadata.

Supports:
  - Direct path to abi.stg / abi_gki_aarch64.stg (6.1 / 6.6 / 6.12 / 6.18)
  - Direct path to libabigail abi_gki_aarch64.xml (GKI 5.15 and OKI 5.10)
  - Kernel source tree directory (auto-detects gki/aarch64/abi.stg,
    android/abi_gki_aarch64.stg or android/abi_gki_aarch64.xml)
  - Optional --override <symvers_file> (e.g. 11-symbol CRC list extracted by `opluschargeboost recon`)

Usage:
  python3 tools/gen_symvers.py <kernel_tree_or_abi> <out/Module.symvers> [--override <extra.symvers>]
"""

import argparse
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

REQUIRED_SYMS = (
    "module_layout",
    "_printk",
    "memset",
    "memcpy",
    "register_kprobe",
    "unregister_kprobe",
    "__stack_chk_fail",
    "kstrtoint",
    "param_ops_bool",
    "param_ops_int",
)
# Only emitted by newer GKI CFI toolchains; 5.15 / 5.10 ABI XMLs lack this symbol.
CFI_CALL_SYM = "alt_cb_patch_nops"


def locate_stg(src: Path) -> Path:
    if src.is_file():
        return src
    if src.is_dir():
        for rel in (
            "gki/aarch64/abi.stg",
            "android/abi_gki_aarch64.stg",
            "android/abi_gki_aarch64.xml",
        ):
            cand = src / rel
            if cand.is_file():
                return cand
    raise FileNotFoundError(
        f"cannot locate GKI ABI metadata under {src} (checked gki/aarch64/abi.stg, "
        f"android/abi_gki_aarch64.stg & android/abi_gki_aarch64.xml)"
    )


def parse_abi_xml(xml_text: str) -> dict[str, int]:
    """Extract {symbol_name: crc} from a GKI libabigail XML ABI dump."""
    by_name: dict[str, int] = {}
    root = ET.fromstring(xml_text)
    for el in root.iter():
        if el.tag.rsplit("}", 1)[-1] != "elf-symbol":
            continue
        name = el.get("name") or ""
        crc = el.get("crc") or ""
        defined = el.get("is-defined", "") in ("yes", "true")
        if not (defined and name and crc):
            continue
        value = int(crc, 0)
        if value != 0:
            by_name[name] = value
    return by_name


def parse_abi_stg(stg_text: str) -> dict[str, int]:
    """Extract {symbol_name: crc} for all defined elf_symbol blocks in abi.stg."""
    by_name: dict[str, int] = {}
    in_sym = False
    name = None
    is_defined = False
    crc = None

    name_re = re.compile(r'^\s*name:\s*"([^"]+)"\s*$')
    crc_re = re.compile(r'^\s*crc:\s*(0x[0-9a-fA-F]+|\d+)\s*$')

    for line in stg_text.splitlines():
        s = line.strip()
        if s == "elf_symbol {":
            in_sym = True
            name = None
            is_defined = False
            crc = None
            continue
        if not in_sym:
            continue
        if s == "}":
            if is_defined and name is not None and crc is not None and crc != 0:
                by_name[name] = crc
            in_sym = False
            continue
        if s == "is_defined: true":
            is_defined = True
            continue
        if name is None:
            m = name_re.match(line)
            if m:
                name = m.group(1)
                continue
        m = crc_re.match(line)
        if m:
            crc = int(m.group(1), 0)

    return by_name


def parse_override_symvers(path: Path) -> dict[str, int]:
    overrides: dict[str, int] = {}
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        parts = line.split()
        if len(parts) >= 2:
            crc = int(parts[0], 0)
            sym = parts[1].strip()
            if crc != 0 and sym:
                overrides[sym] = crc
    return overrides


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="Generate Module.symvers from GKI ABI metadata")
    ap.add_argument("source", help="Path to kernel tree directory, abi.stg or ABI XML file")
    ap.add_argument("output", help="Output Module.symvers path")
    ap.add_argument(
        "--override",
        default="",
        help="Optional symvers override file (e.g. 11 CRCs collected via `opluschargeboost recon`)",
    )
    args = ap.parse_args(argv)

    abi_path = locate_stg(Path(args.source))
    is_xml = abi_path.suffix.lower() == ".xml"
    if is_xml:
        by_name = parse_abi_xml(abi_path.read_text(encoding="utf-8"))
    else:
        by_name = parse_abi_stg(abi_path.read_text(encoding="utf-8"))
    if len(by_name) < 1000:
        sys.stderr.write(
            f"error: parsed too few symbols ({len(by_name)}) from {abi_path}\n"
        )
        return 1

    if args.override:
        ov_path = Path(args.override)
        ov = parse_override_symvers(ov_path)
        by_name.update(ov)
        print(f"applied {len(ov)} override symbols from {ov_path}")

    required = [s for s in REQUIRED_SYMS if s != "_printk"]
    # Linux 5.10 exports printk directly; _printk was introduced in Linux 5.15.
    printk_sym = "_printk" if by_name.get("_printk") else "printk"
    required.append(printk_sym)
    # alt_cb_patch_nops is only present in newer CFI kernels; include when defined.
    if by_name.get(CFI_CALL_SYM):
        required.append(CFI_CALL_SYM)
    missing = [s for s in required if s not in by_name or by_name[s] == 0]
    if missing:
        sys.stderr.write(
            f"error: missing required GKI symbols in {abi_path}: {missing}\n"
        )
        return 1

    out_path = Path(args.output)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    lines = [
        f"{crc:#010x}\t{name}\tvmlinux\tEXPORT_SYMBOL\t\n"
        for name, crc in sorted(by_name.items())
    ]
    with out_path.open("w", encoding="utf-8", newline="\n") as f:
        f.write("".join(lines))
    print(f"generated {out_path} ({len(by_name)} GKI symbols from {abi_path})")
    for s in required:
        print(f"  {by_name[s]:#010x}  {s}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
