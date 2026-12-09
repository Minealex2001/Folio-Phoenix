#!/usr/bin/env python3
"""Validate a Folio v1 repo/ directory produced by gen_stress_vault.py (or the real app).

Checks:
  * every JSON file (tree.json, pages/*/meta.json, pages/*/blocks.jsonl lines, vault/meta.json)
    parses as strict JSON (no duplicate keys, no NaN/Infinity, UTF-8 without BOM);
  * canonical form: re-serialising with sorted keys and compact separators reproduces the bytes;
  * blocks.jsonl: LF only, trailing LF, no blank lines, unique block ids per page, block ids
    prefixed by their page id, no null top-level fields, depth only when > 0;
  * tree.json: every child exists on disk, parentId agrees with the tree, no page listed twice,
    no cycles, every page on disk is reachable from "" or trashed;
  * special-type text payloads parse as JSON.
Prints counts (pages, blocks, per type, largest page, total size). Exit status 1 on any error.
"""

from __future__ import annotations

import argparse
import collections
import json
import os
import sys
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
DEFAULT_REPO = SCRIPT_DIR.parent / "target" / "stress-vault" / "repo"
JSON_TEXT_TYPES = {"table", "toggle", "task", "database", "kanban", "canvas", "column_list",
                   "template_button", "drive"}
ALL_TYPES = [
    "paragraph", "h1", "h2", "h3", "bullet", "numbered", "todo", "toggle", "code", "mermaid",
    "equation", "image", "table", "database", "quote", "divider", "callout", "file", "video",
    "audio", "bookmark", "embed", "toc", "breadcrumb", "child_page", "template_button",
    "column_list", "kanban", "canvas", "task", "meeting_note", "drive", "spotify",
]


def canon(obj) -> str:
    return json.dumps(obj, sort_keys=True, separators=(",", ":"), ensure_ascii=False, allow_nan=False)


def _no_dupes(pairs):
    keys = [k for k, _ in pairs]
    if len(keys) != len(set(keys)):
        raise ValueError(f"duplicate keys: {sorted({k for k in keys if keys.count(k) > 1})}")
    return dict(pairs)


def _reject_const(name):
    raise ValueError(f"non-standard constant {name}")


def strict_parse(raw: bytes):
    """Return (obj, text). Raises ValueError on anything that is not strict JSON."""
    if raw.startswith(b"\xef\xbb\xbf"):
        raise ValueError("UTF-8 BOM present")
    text = raw.decode("utf-8")  # strict
    obj = json.loads(text, object_pairs_hook=_no_dupes, parse_constant=_reject_const)
    return obj, text


class Report:
    def __init__(self, limit: int = 40):
        self.errors: list[str] = []
        self.limit = limit

    def error(self, msg: str):
        self.errors.append(msg)

    def dump(self):
        for e in self.errors[: self.limit]:
            print("ERROR:", e)
        if len(self.errors) > self.limit:
            print(f"... {len(self.errors) - self.limit} more errors")


def check_canonical(rep: Report, path: str, raw: bytes, obj, text: str) -> None:
    if canon(obj).encode("utf-8") != raw:
        rep.error(f"{path}: not in canonical form")
    if b"\r" in raw:
        rep.error(f"{path}: contains CR")


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("repo", nargs="?", default=str(DEFAULT_REPO))
    args = ap.parse_args(argv)
    repo = Path(os.path.abspath(args.repo))
    rep = Report()
    if not (repo / "tree.json").is_file():
        print(f"no tree.json in {repo}")
        return 1

    # tree.json
    tree_raw = (repo / "tree.json").read_bytes()
    try:
        tree, tree_txt = strict_parse(tree_raw)
        check_canonical(rep, "tree.json", tree_raw, tree, tree_txt)
    except ValueError as e:
        print(f"ERROR: tree.json: {e}")
        return 1
    if not isinstance(tree, dict):
        rep.error("tree.json: top level is not an object")
        tree = {}
    if "" not in tree:
        rep.error('tree.json: no root key ""')

    # pages on disk
    pages_dir = repo / "pages"
    pages: dict[str, dict] = {}
    page_dirs: dict[str, Path] = {}
    total_bytes = tree_raw.__len__()
    for prefix in sorted(pages_dir.iterdir()) if pages_dir.is_dir() else []:
        if not prefix.is_dir():
            rep.error(f"pages/: stray file {prefix.name}")
            continue
        for pdir in sorted(prefix.iterdir()):
            if not pdir.is_dir():
                rep.error(f"{prefix.name}/: stray file {pdir.name}")
                continue
            pid = pdir.name
            if pid[:2] != prefix.name:
                rep.error(f"{pid}: stored under wrong shard {prefix.name}")
            meta_path = pdir / "meta.json"
            if not meta_path.is_file():
                rep.error(f"{pid}: missing meta.json")
                continue
            raw = meta_path.read_bytes()
            total_bytes += len(raw)
            try:
                meta, txt = strict_parse(raw)
            except ValueError as e:
                rep.error(f"{pid}/meta.json: {e}")
                continue
            check_canonical(rep, f"{pid}/meta.json", raw, meta, txt)
            if not isinstance(meta, dict) or meta.get("id") != pid:
                rep.error(f"{pid}/meta.json: id does not match directory")
                continue
            if "title" not in meta or not isinstance(meta["title"], str):
                rep.error(f"{pid}/meta.json: missing title")
            for k in ("parentId", "emoji", "trashedAt", "isFolder"):
                if k in meta and meta[k] is None:
                    rep.error(f"{pid}/meta.json: null field {k} must be omitted")
            pages[pid] = meta
            page_dirs[pid] = pdir
            pages[pid]["_blocks"] = 0
            bpath = pdir / "blocks.jsonl"
            if bpath.exists():
                braw = bpath.read_bytes()
                total_bytes += len(braw)
                if braw and not braw.endswith(b"\n"):
                    rep.error(f"{pid}/blocks.jsonl: missing trailing LF")
                if b"\r" in braw:
                    rep.error(f"{pid}/blocks.jsonl: CR in file")
                lines = braw.split(b"\n")
                if lines and lines[-1] == b"":
                    lines = lines[:-1]
                ids = set()
                for i, line in enumerate(lines):
                    if not line.strip():
                        rep.error(f"{pid}/blocks.jsonl:{i + 1}: blank line")
                        continue
                    try:
                        blk, btxt = strict_parse(line)
                    except ValueError as e:
                        rep.error(f"{pid}/blocks.jsonl:{i + 1}: {e}")
                        continue
                    check_canonical(rep, f"{pid}/blocks.jsonl:{i + 1}", line, blk, btxt)
                    if not isinstance(blk, dict):
                        rep.error(f"{pid}/blocks.jsonl:{i + 1}: not an object")
                        continue
                    bid = blk.get("id")
                    if not isinstance(bid, str) or not bid:
                        rep.error(f"{pid}/blocks.jsonl:{i + 1}: missing id")
                    elif bid in ids:
                        rep.error(f"{pid}/blocks.jsonl:{i + 1}: duplicate block id")
                    else:
                        ids.add(bid)
                        if not bid.startswith(pid + "_"):
                            rep.error(f"{pid}/blocks.jsonl:{i + 1}: block id not prefixed by page id")
                    if not isinstance(blk.get("type"), str):
                        rep.error(f"{pid}/blocks.jsonl:{i + 1}: missing type")
                    if not isinstance(blk.get("text"), str):
                        rep.error(f"{pid}/blocks.jsonl:{i + 1}: text missing or not a string")
                    for k, v in blk.items():
                        if v is None:
                            rep.error(f"{pid}/blocks.jsonl:{i + 1}: null field {k}")
                    if "depth" in blk and (not isinstance(blk["depth"], int) or blk["depth"] <= 0):
                        rep.error(f"{pid}/blocks.jsonl:{i + 1}: depth must be an int > 0 when present")
                    if blk.get("type") in JSON_TEXT_TYPES:
                        try:
                            json.loads(blk.get("text") or "null")
                        except ValueError:
                            rep.error(f"{pid}/blocks.jsonl:{i + 1}: {blk['type']} text is not JSON")
                    pages[pid]["_blocks"] += 1
                    pages[pid].setdefault("_types", collections.Counter())[blk.get("type")] += 1
                    pages[pid].setdefault("_rich", 0)
                    if "richTextDeltaJson" in blk:
                        pages[pid]["_rich"] += 1
            pages[pid]["_rich"] = pages[pid].get("_rich", 0)
            if "trashedAt" in meta and not (isinstance(meta["trashedAt"], str) and meta["trashedAt"].endswith("Z")):
                rep.error(f"{pid}/meta.json: trashedAt not an ISO-8601 UTC string")

    # vault/meta.json
    vmeta = repo / "vault" / "meta.json"
    if vmeta.is_file():
        raw = vmeta.read_bytes()
        total_bytes += len(raw)
        try:
            vobj, vtxt = strict_parse(raw)
            check_canonical(rep, "vault/meta.json", raw, vobj, vtxt)
        except ValueError as e:
            rep.error(f"vault/meta.json: {e}")
    else:
        rep.error("vault/meta.json missing")

    # tree <-> pages consistency
    seen_child: collections.Counter[str] = collections.Counter()
    for parent, children in tree.items():
        if not isinstance(children, list):
            rep.error(f"tree.json: value for {parent!r} is not a list")
            continue
        if parent != "" and parent not in pages:
            rep.error(f"tree.json: parent {parent} has no page on disk")
        for c in children:
            seen_child[c] += 1
            if c not in pages:
                rep.error(f"tree.json: child {c} (under {parent or 'root'}) missing on disk")
                continue
            actual = pages[c].get("parentId", "")
            if actual != parent:
                rep.error(f"tree.json: {c} listed under {parent or 'root'} but meta.parentId is {actual or 'root'}")
    for c, n in seen_child.items():
        if n > 1:
            rep.error(f"tree.json: page {c} listed {n} times")

    # reachability and cycles
    reachable: set[str] = set()
    stack = list(tree.get("", []))
    while stack:
        cur = stack.pop()
        if cur in reachable:
            rep.error(f"tree.json: page {cur} reached twice (cycle or duplicate)")
            continue
        reachable.add(cur)
        stack.extend(tree.get(cur, []))
    for pid, meta in pages.items():
        if pid not in reachable and not meta.get("trashedAt"):
            rep.error(f"{pid}: on disk, not reachable from tree root and not trashed")

    # counts
    type_counts: collections.Counter[str] = collections.Counter()
    blocks_total = 0
    largest = ("", 0)
    rich = 0
    emoji_pages = 0
    max_level = 0
    depth_of: dict[str, int] = {}

    def level(pid: str, guard: int = 0) -> int:
        if pid in depth_of:
            return depth_of[pid]
        if guard > 50:
            return 99
        par = pages.get(pid, {}).get("parentId")
        v = 1 if not par else level(par, guard + 1) + 1
        depth_of[pid] = v
        return v

    for pid, meta in pages.items():
        n = meta.get("_blocks", 0)
        blocks_total += n
        type_counts.update(meta.get("_types", {}))
        rich += meta.get("_rich", 0)
        if n > largest[1]:
            largest = (pid, n)
        if meta.get("emoji"):
            emoji_pages += 1
        max_level = max(max_level, level(pid))
    trashed = sum(1 for m in pages.values() if m.get("trashedAt"))
    big_folders = sorted(((len(v), k) for k, v in tree.items()
                          if k != "" and isinstance(v, list) and len(v) >= 100), reverse=True)
    corrupt_suspect = sum(1 for k, v in tree.items() if isinstance(v, list) and len(v) == len(pages) and len(pages) > 1)
    cov_missing = [t for t in ALL_TYPES if type_counts.get(t, 0) < 50]

    print(f"repo: {repo}")
    print(f"pages on disk: {len(pages)}  reachable: {len(reachable & set(pages))}  trashed: {trashed}")
    print(f"max tree level: {max_level}  emoji pages: {emoji_pages}  folders with 100+ children: {len(big_folders)}")
    print(f"top-level blocks (lines): {blocks_total}  richTextDeltaJson: {rich}")
    print(f"largest page: {largest[0]} with {largest[1]} blocks")
    print(f"total size (tree.json + meta + blocks + vault meta): {total_bytes / 1_000_000:.2f} MB")
    print("blocks per type:")
    for t, n in sorted(type_counts.items(), key=lambda kv: -kv[1]):
        print(f"  {t:18s} {n}")
    print(f"types below 50 occurrences: {cov_missing or 'none'}")
    if corrupt_suspect:
        print(f"NOTE: {corrupt_suspect} tree key(s) list every page (corrupt-tree pattern)")
    rep.dump()
    if rep.errors:
        print(f"FAILED: {len(rep.errors)} error(s)")
        return 1
    print("OK: all checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
