# Folio stress-test vault tools

Two scripts (Python 3, standard library only) that generate and check a synthetic Folio v1 notebook (`repo/` layout).

## Commands

    python tools/gen_stress_vault.py                 # default: target/stress-vault/repo, seed 1
    python tools/gen_stress_vault.py --seed 7 --out D:/scratch/vault/repo
    python tools/gen_stress_vault.py --corrupt-tree --out D:/scratch/corrupt/repo
    python tools/check_stress_vault.py               # validates the default output
    python tools/check_stress_vault.py <repo-dir>

Repo reader check (PowerShell, from the repo root):

    pwsh -NoProfile -File ./x.ps1 run -p folio-core --release --example vault_stats -- "E:\Repositories\Folio\Octavo\target\stress-vault\repo"

## Generator options

| Option | Default | Meaning |
|---|---|---|
| `--out` | `target/stress-vault/repo` | Output `repo/` directory (`target/` is git-ignored). |
| `--seed` | 1 | Deterministic output for a given seed and sizes. |
| `--pages` | 1200 | Total pages, including the dedicated pages. |
| `--max-depth` | 5 | Maximum tree level (roots are level 1). |
| `--huge-blocks` | 10000 | Blocks in the mixed page. |
| `--long-blocks` | 2000 | Long paragraphs (300–1500 chars each). |
| `--deep-items` | 1000 | Nested list items, depth 0–6. |
| `--code-blocks` | 300 | Code blocks in various languages (about 10% are 200+ lines). |
| `--tables` | 200 | Tables, up to 30 columns by 12 rows. |
| `--per-special` | 60 | Top-level blocks on each special-type page. |
| `--rich-delta-rate` | 0.02 | Share of text blocks with `richTextDeltaJson`. |
| `--appearance-rate` | 0.03 | Share of text blocks with `appearance`. |
| `--corrupt-tree` | off | Write `tree.json` the old buggy way (every parent key lists all page ids). |

The generator refuses to write inside `%APPDATA%`, to a filesystem root, or into a non-empty directory unless it carries the `.folio-stress-vault` marker written by a previous run.

## Output layout

    repo/tree.json                         parentId -> ordered child ids ("" = roots)
    repo/pages/<id[:2]>/<id>/meta.json
    repo/pages/<id[:2]>/<id>/blocks.jsonl  one canonical block per line (LF)
    repo/vault/meta.json
    repo/.folio-stress-vault               marker written by the generator

All JSON is canonical (sorted keys, compact separators, UTF-8, no BOM, null fields omitted).

## Checker

`check_stress_vault.py` parses every file strictly (no duplicate keys, no NaN), checks canonical bytes, checks block structure and ids, checks the tree against `meta.parentId`, checks that every page is reachable or trashed, and checks that special-type `text` payloads are JSON. It prints counts per block type, the largest page and the total size. It exits 1 on any error. `--corrupt-tree` output is expected to fail.

## Flutter (old app) backup ZIP

`make_flutter_backup.py` turns a `repo/` directory into a plain backup ZIP that the old Flutter Folio app can import (Settings, "Importar copia (.zip)", which adds a NEW notebook).

    python tools/make_flutter_backup.py target/stress-vault-flutter/repo target/stress-vault-flutter/folio-stress-backup.zip --verify

ZIP (all entries stored): `manifest.json` (`{"formatVersion":1,"exportedAt":...,"appName":"Folio"}`), `vault.bin` (raw UTF-8 JSON of the VaultPayload, version 16), `vault.mode` (`plain`). Pages are ordered depth-first by `tree.json`, then leftovers (trashed) by id. `--verify` re-reads the ZIP and checks that a reimplementation of the app's `decompose` reproduces `repo/` byte for byte.
