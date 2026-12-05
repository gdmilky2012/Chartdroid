#!/usr/bin/env python3
"""
patch_mainlevelsmod.py
======================

Removes the login / "subscription" gate from the Geode mod
``waboo.mainlevelsmod`` (Windows x64 DLL inside the ``.geode`` archive).

How the gate works (static analysis, no execution)
--------------------------------------------------

    state        = global auth-state object
    state[0]     = "loaded / initialised" flag
    state[1]     = "logged in / subscription active" flag
    state+0x10   = session token (std::string)
    state+0x30   = e-mail        (std::string)

Patch 1 - the pack-list gate
~~~~~~~~~~~~~~~~~~~~~~~~~~~~
The mod-menu entry point does:

    48 8B 05 ?? ?? ?? ??   mov  rax, [rip + state]   ; state singleton
    80 78 01 01            cmp  byte [rax + 1], 1     ; logged in?
    75 38                  jne  not_logged_in         ; <-- gate
    48 8D 05 ?? ?? ?? ??   lea  rax, [rip + ...]      ; pack-list branch

When ``state[1] != 1`` the mod shows the login popup instead of the
level-pack list.  We replace the two-byte ``jne`` with ``90 90`` (NOP
NOP), so execution always falls through into the pack-list branch.
The pack list itself (``PackListLayer``) is built from the local ``.lpk``
files and never consults the auth state, so every pack becomes available
and enterable.

Patch 2 - the main-menu Play button
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~
The ``MenuLayer::onPlay`` hook only opens the active level pack when the
mod believes it is logged in:

    48 8B 05 ?? ?? ?? ??   mov  rax, [rip + state]
    80 78 01 01            cmp  byte [rax + 1], 1     ; logged in?
    75 18                  jne  original_on_play      ; <-- gate
    E8 ?? ?? ?? ??         call get_manager
    48 83 78 70 00         cmp  qword [rax + 0x70], 0 ; pack loaded?
    74 0C                  je   original_on_play
    ...                    jmp  open_pack_layer

Without this patch the "Use" button loads the pack, but pressing Play
still opens the vanilla level select.  We NOP the ``jne`` so the hook
checks for a loaded pack regardless of the login flag.  When no pack is
loaded it still falls through to the original ``onPlay``.

Patch 3 - the startup re-validation hook
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~
Another hook revalidates a saved session and calls the auth server when
a token is present but ``state[1] == 0``:

    48 8B 05 ?? ?? ?? ??   mov  rax, [rip + state]
    48 83 78 20 00         cmp  qword [rax + 0x20], 0  ; token empty?
    74 26                  je   return                 ; <-- gate
    80 78 01 00            cmp  byte [rax + 1], 0
    75 20                  jne  return
    ...                    jmp  login/revalidate

We turn the ``je`` into an unconditional ``jmp`` (``EB 26``), so the hook
always returns and never touches the network.  This patch is optional:
if the signature is not present the patcher warns and continues.

The patcher only reads and rewrites bytes inside the archive.  It never
loads, maps, or executes the DLL / .so.

Usage:
    python patch_mainlevelsmod.py [INPUT.geode] [-o OUTPUT.geode] [--dry-run]

Defaults:
    INPUT  = waboo.mainlevelsmod.geode
    OUTPUT = waboo.mainlevelsmod.patched.geode
"""

from __future__ import annotations

import argparse
import os
import sys
import zipfile
from dataclasses import dataclass


@dataclass(frozen=True)
class Patch:
    name: str
    sig: bytes
    at: int          # offset inside sig to overwrite
    repl: bytes      # replacement bytes
    ctx_before: bytes = b""
    ctx_after: bytes = b""
    ctx_before_gap: int = 0   # bytes between ctx_before and sig (e.g. disp32)
    required: bool = True


PATCHES: tuple[Patch, ...] = (
    # cmp byte [rax+1],1 ; jne not_logged_in   ->   ... ; nop nop
    Patch(
        name="pack-list login gate",
        sig=bytes.fromhex("807801017538"),
        at=4,
        repl=b"\x90\x90",
        ctx_before=bytes.fromhex("488b05"),   # mov rax,[rip+state]
        ctx_before_gap=4,                     # ... + disp32
        ctx_after=bytes.fromhex("488d05"),    # lea rax,[rip+...]
        required=True,
    ),
    # cmp byte [rax+1],1 ; jne original_on_play -> ... ; nop nop
    Patch(
        name="menu Play button gate",
        sig=bytes.fromhex("807801017518"),
        at=4,
        repl=b"\x90\x90",
        ctx_before=bytes.fromhex("488b05"),   # mov rax,[rip+state]
        ctx_before_gap=4,                     # ... + disp32
        ctx_after=bytes.fromhex("e8"),        # call get_manager
        required=True,
    ),
    # cmp qword [rax+0x20],0 ; je return      ->   ... ; jmp return
    Patch(
        name="startup re-validation hook",
        sig=bytes.fromhex("48837820007426"),
        at=5,
        repl=b"\xeb",                          # je -> jmp (same target)
        ctx_after=bytes.fromhex("80780100"),   # cmp byte [rax+1],0
        required=False,
    ),
)


def patched_sig(p: Patch) -> bytes:
    return p.sig[:p.at] + p.repl + p.sig[p.at + len(p.repl):]


def locate(blob: bytes, p: Patch) -> list[int]:
    hits: list[int] = []
    start = 0
    while True:
        i = blob.find(p.sig, start)
        if i < 0:
            break
        ok = True
        if p.ctx_before:
            lo = i - p.ctx_before_gap - len(p.ctx_before)
            hi = i - p.ctx_before_gap
            ok = ok and lo >= 0 and blob[lo:hi] == p.ctx_before
        if p.ctx_after:
            j = i + len(p.sig)
            ok = ok and blob[j:j + len(p.ctx_after)] == p.ctx_after
        if ok:
            hits.append(i)
        start = i + 1
    return hits


def apply_patches(blob: bytes) -> tuple[bytes, list[tuple[Patch, int]]]:
    out = bytearray(blob)
    applied: list[tuple[Patch, int]] = []

    for p in PATCHES:
        hits = locate(blob, p)
        if not hits:
            if p.required:
                if patched_sig(p) in blob:
                    raise SystemExit("[-] already patched: %s" % p.name)
                raise SystemExit(
                    "[-] required signature not found: %s\n"
                    "    (is this really waboo.mainlevelsmod v1.0.1?)" % p.name
                )
            print("[!] optional patch not found, skipped: %s" % p.name)
            continue
        if len(hits) > 1:
            raise SystemExit(
                "[-] ambiguous signature for %s: %s"
                % (p.name, ", ".join("0x%x" % h for h in hits))
            )
        off = hits[0]
        site = off + p.at
        out[site:site + len(p.repl)] = p.repl
        applied.append((p, site))

    return bytes(out), applied


def clone_info(info: zipfile.ZipInfo) -> zipfile.ZipInfo:
    zi = zipfile.ZipInfo(filename=info.filename, date_time=info.date_time)
    zi.compress_type = info.compress_type
    zi.external_attr = info.external_attr
    zi.internal_attr = info.internal_attr
    zi.create_system = info.create_system
    zi.comment = info.comment
    zi.extra = info.extra
    return zi


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="Patch waboo.mainlevelsmod login gate")
    ap.add_argument("input", nargs="?", default="waboo.mainlevelsmod.geode")
    ap.add_argument("-o", "--output", default=None)
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args(argv)

    src = os.path.abspath(args.input)
    if not os.path.isfile(src):
        alt = os.path.join(os.path.dirname(os.path.abspath(__file__)), args.input)
        if os.path.isfile(alt):
            src = alt
    if not os.path.isfile(src):
        print("[-] input not found: %s" % src)
        return 2

    out = args.output or (os.path.splitext(src)[0] + ".patched.geode")
    out = os.path.abspath(out)

    with zipfile.ZipFile(src, "r") as zin:
        names = zin.namelist()
        dll_names = [n for n in names if n.lower().endswith(".dll")]
        if not dll_names:
            print("[-] no .dll inside the archive (Windows build not found)")
            return 3
        if len(dll_names) > 1:
            print("[!] several DLLs found, patching all: %s" % dll_names)

        print("[*] archive : %s" % src)
        print("[*] output  : %s" % out)
        print("[*] dll(s)  : %s" % ", ".join(dll_names))

        patched: dict[str, bytes] = {}
        sites: dict[str, list[tuple[Patch, int]]] = {}
        for n in dll_names:
            blob = zin.read(n)
            new_blob, applied = apply_patches(blob)
            diff = [k for k in range(len(blob)) if blob[k] != new_blob[k]]
            # expected diff positions come from the applied patches
            expect = []
            for p, s in applied:
                expect.extend(range(s, s + len(p.repl)))
            if diff != sorted(expect):
                print("[-] internal error: unexpected diff %r" % diff[:8])
                return 4
            patched[n] = new_blob
            sites[n] = applied
            print("[+] %s" % n)
            for p, s in applied:
                print("    %-28s offset 0x%x  %s -> %s"
                      % (p.name + ":", s,
                         blob[s:s + len(p.repl)].hex(" "),
                         new_blob[s:s + len(p.repl)].hex(" ")))

        if args.dry_run:
            print("[*] dry run: nothing written")
            return 0

        tmp = out + ".tmp"
        with zipfile.ZipFile(tmp, "w", compresslevel=9) as zout:
            for info in zin.infolist():
                data = patched.get(info.filename)
                if data is None:
                    data = zin.read(info.filename)
                zout.writestr(clone_info(info), data)
        os.replace(tmp, out)

    # --- verification (bytes only, never executes anything) ---------------
    with zipfile.ZipFile(out, "r") as zchk:
        for n in dll_names:
            blob = zchk.read(n)
            for p, s in sites[n]:
                if blob[s:s + len(p.repl)] != p.repl:
                    print("[-] verification failed for %s in %s" % (p.name, n))
                    return 5
            # required signature must be gone at its original site
            for p, s in sites[n]:
                orig = s - p.at
                if p.required and blob[orig:orig + len(p.sig)] == p.sig:
                    print("[-] verification failed: signature still present (%s)" % p.name)
                    return 5
    print("[+] verification OK")
    print("[+] done: %s" % out)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
