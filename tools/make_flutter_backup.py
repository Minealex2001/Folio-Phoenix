#!/usr/bin/env python3
"""Build a plain Folio (Flutter app) backup ZIP from a v1 `repo/` directory.

Inverse of FolioApp lib/git/vault_payload_converters.dart VaultPayloadToTree.decompose:
tree.json + pages/<id[:2]>/<id>/{meta.json,blocks.jsonl} + vault/meta.json  ->  VaultPayload JSON.

ZIP layout (what exportVaultZip writes for a plain vault, all entries STORED):
    manifest.json   {"formatVersion":1,"exportedAt":"<utc iso>","appName":"Folio"}
    vault.bin       raw UTF-8 JSON of the VaultPayload (no header, no compression, no encryption)
    vault.mode      the text "plain"

Usage:
    python tools/make_flutter_backup.py <repo-dir> <out.zip> [--verify]

Standard library only. --verify re-reads the ZIP, re-implements decompose and
compares it byte-for-byte with the input repo/.
"""
import argparse
import datetime
import json
import os
import sys
import zipfile

PAYLOAD_VERSION = 16  # kVaultPayloadVersion in lib/data/vault_payload.dart
BACKUP_FORMAT_VERSION = 1  # kVaultBackupFormatVersion


def canon(obj):
    """canonicalJson of the app: sorted keys, compact, non-ASCII kept."""
    return json.dumps(obj, sort_keys=True, separators=(",", ":"), ensure_ascii=False)


def read_json(path):
    with open(path, "rb") as f:
        return json.loads(f.read().decode("utf-8"))


def load_repo(repo):
    tree = read_json(os.path.join(repo, "tree.json"))
    vmeta_path = os.path.join(repo, "vault", "meta.json")
    vmeta = read_json(vmeta_path) if os.path.exists(vmeta_path) else {}
    pages = {}
    pages_dir = os.path.join(repo, "pages")
    for prefix in sorted(os.listdir(pages_dir)):
        pdir = os.path.join(pages_dir, prefix)
        if not os.path.isdir(pdir):
            continue
        for pid in sorted(os.listdir(pdir)):
            d = os.path.join(pdir, pid)
            mp = os.path.join(d, "meta.json")
            if not os.path.isfile(mp):
                continue
            page = read_json(mp)
            blocks = []
            bp = os.path.join(d, "blocks.jsonl")
            if os.path.isfile(bp):
                with open(bp, "rb") as f:
                    for line in f.read().decode("utf-8").split("\n"):
                        if line.strip():
                            blocks.append(json.loads(line))
            page["blocks"] = blocks
            pages[page["id"]] = page
    return tree, vmeta, pages


def order_pages(tree, pages):
    """Depth-first from the roots following tree.json, then leftovers (e.g. trashed) sorted by id."""
    seen, out = set(), []

    def visit(parent):
        for cid in tree.get(parent, []):
            if cid in pages and cid not in seen:
                seen.add(cid)
                out.append(pages[cid])
                visit(cid)

    visit("")
    for pid in sorted(pages):
        if pid not in seen:
            seen.add(pid)
            out.append(pages[pid])
    return out


def build_payload(repo):
    tree, vmeta, pages = load_repo(repo)
    # Mirrors VaultPayload.toJson(): always-present keys, optional keys only when non-empty.
    payload = {
        "version": PAYLOAD_VERSION,
        "pages": order_pages(tree, pages),
        "pageRevisions": {},
        "pageAcl": {},
        "localProfiles": [],
        "comments": [],
        "aiChatThreads": [],
        "aiActiveChatIndex": vmeta.get("aiActiveChatIndex", 0),
    }
    name = str(vmeta.get("displayName", "")).strip()
    if name:
        payload["displayName"] = name
    if tree:
        payload["pageOrderByParent"] = tree
    if vmeta.get("pageTombstones"):
        payload["pageTombstones"] = vmeta["pageTombstones"]
    if vmeta.get("syncClock", 0) > 0:
        payload["syncClock"] = vmeta["syncClock"]
    if vmeta.get("mcpReadablePageIds"):
        payload["mcpReadablePageIds"] = vmeta["mcpReadablePageIds"]
    return payload


def payload_bytes(payload):
    # Dart jsonEncode(toJson()) -> UTF-8. Key order is irrelevant to the reader.
    return json.dumps(payload, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def write_zip(payload, out):
    manifest = json.dumps(
        {
            "formatVersion": BACKUP_FORMAT_VERSION,
            "exportedAt": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.%fZ"),
            "appName": "Folio",
        },
        separators=(",", ":"),
    )
    os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
    with zipfile.ZipFile(out, "w", zipfile.ZIP_STORED) as z:
        for name, data in (
            ("manifest.json", manifest.encode("utf-8")),
            ("vault.bin", payload_bytes(payload)),
            ("vault.mode", b"plain"),
        ):
            zi = zipfile.ZipInfo(name, date_time=(2026, 1, 1, 0, 0, 0))
            zi.compress_type = zipfile.ZIP_STORED
            zi.external_attr = 0o644 << 16
            z.writestr(zi, data)


# ---------------------------------------------------------------- verification
def decompose(payload):
    """Re-implementation of VaultPayloadToTree.decompose -> {relative path: bytes}."""
    files = {}
    files["tree.json"] = canon(payload.get("pageOrderByParent", {})).encode("utf-8")
    for page in payload["pages"]:
        pid = page["id"]
        prefix = pid[:2] if len(pid) >= 2 else "xx"
        meta = {"id": pid, "title": page.get("title", "Untitled")}
        if (page.get("emoji") or "").strip():
            meta["emoji"] = page["emoji"].strip()
        if page.get("parentId") is not None:
            meta["parentId"] = page["parentId"]
        if page.get("isFolder"):
            meta["isFolder"] = True
        if page.get("trashedAt") is not None:
            meta["trashedAt"] = page["trashedAt"]
        if page.get("properties"):
            meta["properties"] = page["properties"]
        if page.get("tags"):
            meta["tags"] = page["tags"]
        base = "pages/%s/%s/" % (prefix, pid)
        files[base + "meta.json"] = canon(meta).encode("utf-8")
        lines = [canon(b) for b in page["blocks"]]
        if lines:
            files[base + "blocks.jsonl"] = ("\n".join(lines) + "\n").encode("utf-8")
    vm = {
        "displayName": payload.get("displayName", ""),
        "aiActiveChatIndex": payload.get("aiActiveChatIndex", 0),
        "syncClock": payload.get("syncClock", 0),
    }
    if payload.get("pageTombstones"):
        vm["pageTombstones"] = payload["pageTombstones"]
    if payload.get("mcpReadablePageIds"):
        vm["mcpReadablePageIds"] = sorted(payload["mcpReadablePageIds"])
    files["vault/meta.json"] = canon(vm).encode("utf-8")
    return files


def read_repo_files(repo):
    out = {}
    for root, _dirs, names in os.walk(repo):
        for n in names:
            if n.startswith("."):
                continue  # .folio-stress-vault marker
            full = os.path.join(root, n)
            rel = os.path.relpath(full, repo).replace("\\", "/")
            with open(full, "rb") as f:
                out[rel] = f.read()
    return out


def verify(zip_path, repo):
    problems = []
    with zipfile.ZipFile(zip_path) as z:
        names = z.namelist()
        if z.testzip() is not None:
            problems.append("zip CRC error")
        if sorted(names) != ["manifest.json", "vault.bin", "vault.mode"]:
            problems.append("unexpected entries: %r" % names)
        manifest = json.loads(z.read("manifest.json").decode("utf-8"))
        if manifest.get("formatVersion") != 1:
            problems.append("formatVersion != 1")
        if z.read("vault.mode").decode("utf-8").strip().lower() != "plain":
            problems.append("vault.mode not plain")
        raw = z.read("vault.bin")
        payload = json.loads(raw.decode("utf-8"))  # same as VaultPayload.decodeUtf8
        if not isinstance(payload, dict):
            problems.append("payload is not an object")
    got = decompose(payload)
    want = read_repo_files(repo)
    for k in sorted(set(want) | set(got)):
        if k not in got:
            problems.append("missing after round trip: " + k)
        elif k not in want:
            problems.append("extra after round trip: " + k)
        elif got[k] != want[k]:
            problems.append("byte mismatch: " + k)
    return problems, len(want), len(payload["pages"]), sum(len(p["blocks"]) for p in payload["pages"])


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("repo")
    ap.add_argument("out")
    ap.add_argument("--verify", action="store_true", help="round-trip check after writing")
    a = ap.parse_args()
    payload = build_payload(a.repo)
    write_zip(payload, a.out)
    print("wrote %s (%d bytes), %d pages" % (a.out, os.path.getsize(a.out), len(payload["pages"])))
    if a.verify:
        problems, nfiles, npages, nblocks = verify(a.out, a.repo)
        print("round trip: %d repo files, %d pages, %d blocks" % (nfiles, npages, nblocks))
        if problems:
            for p in problems[:20]:
                print("FAIL:", p)
            sys.exit(1)
        print("round trip OK: decompose(payload) == repo/ byte for byte")


if __name__ == "__main__":
    main()
