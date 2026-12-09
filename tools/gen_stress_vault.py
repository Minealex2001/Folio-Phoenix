#!/usr/bin/env python3
"""Generate a synthetic Folio v1 "stress test" notebook (repo/ on-disk layout).

Layout (mirrors VaultPayloadToTree.decompose in FolioApp lib/git/vault_payload_converters.dart):

  <out>/tree.json                          parentId -> ordered child ids ("" = roots)
  <out>/pages/<id[:2]>/<id>/meta.json      page metadata
  <out>/pages/<id[:2]>/<id>/blocks.jsonl   one canonical FolioBlock per line (LF)
  <out>/vault/meta.json                    displayName, aiActiveChatIndex, syncClock, ...

Canonical JSON: sorted keys, compact separators, UTF-8 without BOM, null fields omitted,
`depth` only when > 0, no trailing newline except after the last blocks.jsonl line.

All text is synthetic (lorem-style Spanish/English, accents, emoji, CJK, RTL, ZWJ, combining marks).
Output is deterministic for a given --seed and sizes.

Safety: refuses to write inside %APPDATA%, to a filesystem root, or into a non-empty directory
that was not created by this script (recognised by a marker file).
"""

from __future__ import annotations

import argparse
import collections
import datetime as dt
import json
import os
import random
import shutil
import sys
import time
import uuid
from pathlib import Path

MARKER_NAME = ".folio-stress-vault"
MARKER_TOKEN = "folio-stress-vault generator v1"
SCRIPT_DIR = Path(__file__).resolve().parent
DEFAULT_OUT = SCRIPT_DIR.parent / "target" / "stress-vault" / "repo"

# Every block type known to block.dart / block_type_catalog.dart plus the types seen in real data.
ALL_TYPES = [
    "paragraph", "h1", "h2", "h3", "bullet", "numbered", "todo", "toggle", "code", "mermaid",
    "equation", "image", "table", "database", "quote", "divider", "callout", "file", "video",
    "audio", "bookmark", "embed", "toc", "breadcrumb", "child_page", "template_button",
    "column_list", "kanban", "canvas", "task", "meeting_note", "drive", "spotify",
]
SPECIAL_TYPES = [
    "database", "kanban", "task", "toggle", "callout", "column_list", "mermaid", "equation",
    "image", "file", "video", "audio", "bookmark", "embed", "toc", "breadcrumb", "child_page",
    "template_button", "meeting_note", "canvas", "drive", "spotify",
]
TEXT_TYPES = ("paragraph", "h1", "h2", "h3", "bullet", "numbered", "todo", "quote", "callout")

MIX_WEIGHTS = {
    "paragraph": 22, "bullet": 9, "numbered": 5, "todo": 7, "h1": 2, "h2": 4, "h3": 3,
    "quote": 3, "callout": 3, "code": 2, "table": 2, "toggle": 2, "column_list": 1,
    "divider": 1.5, "image": 1, "file": 1, "video": 1, "audio": 1, "bookmark": 1, "embed": 1,
    "toc": 0.3, "breadcrumb": 0.3, "child_page": 1, "template_button": 0.5, "database": 0.4,
    "kanban": 0.3, "task": 1.5, "canvas": 0.3, "mermaid": 0.6, "equation": 0.6,
    "meeting_note": 0.3, "drive": 0.3, "spotify": 0.3,
}
SMALL_WEIGHTS = {
    "paragraph": 30, "h2": 6, "h1": 2, "h3": 3, "bullet": 10, "numbered": 4, "todo": 8,
    "quote": 3, "callout": 3, "code": 2, "divider": 2, "table": 2, "toggle": 2, "image": 1,
    "bookmark": 1, "file": 1, "child_page": 1, "equation": 0.5, "mermaid": 0.3, "toc": 0.3,
}
NESTED_CHOICES = ["paragraph", "bullet", "todo", "code", "image", "quote", "callout"]

ES_WORDS = [
    "reunión", "presupuesto", "también", "información", "análisis", "versión", "días", "niño",
    "árbol", "canción", "compañía", "estratégico", "garantía", "México", "ingeniería", "público",
    "área", "cómo", "qué", "proyecto", "equipo", "objetivo", "resultado", "próxima", "semana",
    "revisión", "documentación", "pendiente", "conclusiones", "mañana", "decisión", "acción",
    "lógica", "hipótesis", "método", "fácil", "rápido", "nota", "idea", "borrador", "gráfico",
    "cálculo", "pingüino", "ñandú", "jalapeño", "aquí", "allí", "sofá", "bilingüe", "tarea",
    "cliente", "entrega", "riesgo", "mejora", "vergüenza", "azúcar", "corazón", "fotografía",
]
EN_WORDS = [
    "meeting", "notes", "roadmap", "budget", "release", "design", "backlog", "sprint", "review",
    "summary", "decision", "owner", "deadline", "customer", "feedback", "prototype", "migration",
    "incident", "retrospective", "onboarding", "checklist", "milestone", "dependency", "planning",
    "metrics", "quality", "latency", "lorem", "ipsum", "dolor", "amet", "consectetur",
    "adipiscing", "elit", "sed", "eiusmod", "tempor", "incididunt", "labore", "magna",
]
EMOJI = [
    "🚀", "📝", "✅", "📌", "🔥", "💡", "📚", "🧪", "🗂️", "🎯", "👍🏽", "👨‍👩‍👧‍👦",
    "🇪🇸", "🏳️‍🌈", "☕", "🙂", "🧭", "🦊", "🌿", "🎧", "📎", "🛠️",
]
CJK_TEXTS = [
    "会议记录：项目进度与风险评估。",
    "日本語のメモです。今日はよい天気ですね。",
    "한국어 문장 테스트입니다. 회의 메모.",
    "这是一个较长的中文段落，用于测试换行与字符宽度，并包含标点符号。",
]
RTL_TEXTS = [
    "مرحبا بالعالم، هذا نص تجريبي للاختبار.",
    "שלום עולם, זהו טקסט לדוגמה בעברית.",
    "نص مختلط: abc مرحبا 123 שלום xyz",
]
COMBINING_TEXTS = [
    "Combinados: é ñ å ö ü",
    "Acentos descompuestos: café, niño, piñá ŕpido",
]
ZWJ_TEXTS = [
    "Familia: 👨‍👩‍👧‍👦 y técnico: 👩‍💻",
    "Bandera y tono: 🇲🇽 👍🏽 🏳️‍⚧️",
]
EDGE_TEXTS = [
    "**negrita sin cerrar", "*cursiva a medias", "`código sin cierre", "~~tachado abierto",
    "<u>subrayado sin cerrar", "***triple*** y ***otro sin cerrar", "a * b * c = 3",
    "snake_case_identificador_largo", "\\*escapado\\* con barra", "[enlace roto](",
    "[texto vacío]()", "# no es un título", "- no es una lista", "| no | es | tabla |",
    "tab\tseparado\tcon\ttabuladores", "   ", "\t\t", "", " nbsp  entre espacios",
    "línea con espacio final   ", "x" * 400, "Pneumonoultramicroscópico" * 12,
    "**a *b `c` ~~d~~ e* f**", "~~**<u>todo</u>**~~", "<u>**`mix`**</u>",
]
MERMAID = [
    "graph TD\n  A[Inicio] --> B{¿Listo?}\n  B -->|Sí| C[Fin]\n  B -->|No| A",
    "sequenceDiagram\n  Ana->>Luis: Hola\n  Luis-->>Ana: ¡Buenas!",
    "flowchart LR\n  x[Entrada] --> y((Proceso)) --> z[Salida]",
    "gantt\n  title Plan\n  section Fase 1\n  Diseño :a1, 2026-01-01, 10d",
]
EQUATIONS = [
    r"\sum_{i=1}^{n} i = \frac{n(n+1)}{2}",
    r"e^{i\pi} + 1 = 0",
    r"\int_0^1 x^2\,dx = \frac{1}{3}",
    r"\nabla \cdot \mathbf{E} = \frac{\rho}{\varepsilon_0}",
]
CODE_LANGS = [
    "dart", "javascript", "typescript", "python", "rust", "go", "java", "kotlin", "swift", "c",
    "cpp", "csharp", "sql", "bash", "json", "yaml", "html", "css", "markdown", "xml", "ruby", "php",
]
COMMENT_PREFIX = {"python": "#", "ruby": "#", "bash": "#", "yaml": "#", "sql": "--"}
PRIORITIES = ["lowest", "low", "medium", "high", "highest"]
TASK_STATUSES = ["todo", "in_progress", "done"]
BOOKMARK_TYPES = ["decision", "actionItem", "question", "note", "important"]
CANVAS_COLORS = ["#FFF3B0", "#CDE7FF", "#D6F5D6", "#F8D7DA"]
CANVAS_SHAPES = ["rectangle", "roundedRectangle", "ellipse"]


def canon(obj) -> str:
    """Canonical JSON matching Dart canonicalJson: sorted keys, compact, raw UTF-8."""
    return json.dumps(obj, sort_keys=True, separators=(",", ":"), ensure_ascii=False, allow_nan=False)


def iso_ms(d: dt.datetime) -> str:
    return f"{d:%Y-%m-%dT%H:%M:%S}.{d.microsecond // 1000:03d}Z"


# ---------------------------------------------------------------------------
# Output safety
# ---------------------------------------------------------------------------

def _norm(p: str) -> str:
    return os.path.normcase(os.path.realpath(p))


def _is_within(child: str, parent: str) -> bool:
    try:
        return os.path.commonpath([child, parent]) == parent
    except ValueError:  # different drives
        return False


def check_output_path(out: Path) -> None:
    real = _norm(str(out))
    appdata = os.environ.get("APPDATA") or os.path.join(os.path.expanduser("~"), "AppData", "Roaming")
    roots = {_norm(appdata)}
    for root in roots:
        if real == root or _is_within(real, root):
            sys.exit(f"REFUSED: output {out} is inside %APPDATA% ({appdata}).")
    if Path(real).parent == Path(real):
        sys.exit(f"REFUSED: output {out} is a filesystem root.")
    if out.exists():
        if not out.is_dir():
            sys.exit(f"REFUSED: {out} exists and is not a directory.")
        if any(out.iterdir()):
            marker = out / MARKER_NAME
            if not marker.is_file() or marker.read_text(encoding="utf-8").strip() != MARKER_TOKEN:
                sys.exit(
                    f"REFUSED: {out} is not empty and was not created by this generator "
                    f"(no {MARKER_NAME} marker). Choose another --out."
                )


def prepare_output(out: Path) -> None:
    if out.exists() and any(out.iterdir()):
        shutil.rmtree(out)  # only reached for directories carrying our marker
    out.mkdir(parents=True, exist_ok=True)
    (out / MARKER_NAME).write_text(MARKER_TOKEN + "\n", encoding="utf-8")


# ---------------------------------------------------------------------------
# Generator
# ---------------------------------------------------------------------------

class Generator:
    def __init__(self, args: argparse.Namespace):
        self.args = args
        self.rng = random.Random(args.seed)
        self.all_page_ids: list[str] = []
        self.file_seq = 0

    # -- primitives ---------------------------------------------------------
    def uuid(self) -> str:
        return str(uuid.UUID(int=self.rng.getrandbits(128), version=4))

    def bid(self, page_id: str) -> str:
        return f"{page_id}_{self.uuid()}"

    def next_file_no(self) -> int:
        self.file_seq += 1
        return self.file_seq

    def words(self, lo: int, hi: int) -> list[str]:
        n = self.rng.randint(lo, hi)
        return [self.rng.choice(ES_WORDS if self.rng.random() < 0.6 else EN_WORDS) for _ in range(n)]

    def sentence(self, lo: int = 4, hi: int = 16) -> str:
        s = " ".join(self.words(lo, hi))
        return s[:1].upper() + s[1:] + self.rng.choice([".", ".", ".", "!", "?"])

    def inline(self) -> str:
        s = " ".join(self.words(1, 3))
        t = self.rng.choice(EN_WORDS)
        slug = self.rng.choice(EN_WORDS)
        forms = [
            f"**{s}**", f"*{s}*", f"_{s}_", f"`{s}`", f"~~{s}~~", f"<u>{s}</u>",
            f"[{s}](https://example.com/{slug})", f"**{s} *{t}***",
            f"*[{s}](https://example.org/{slug})*", f"~~**{s}**~~", f"<u>**{s}**</u>",
            f"[`{s}`](https://example.com/code/{slug})", f"**`{s}`**", f"***{s}***",
            f"[**{s}**](https://example.net/{slug}) y `{t}`", f"<u>~~{s}~~</u> *{t}*",
        ]
        return self.rng.choice(forms)

    def rich_text(self) -> str:
        parts = [self.sentence()]
        for _ in range(self.rng.randint(0, 3)):
            parts.append(self.inline() if self.rng.random() < 0.6 else self.sentence(2, 8))
        return " ".join(parts)

    def text_for(self) -> str:
        r = self.rng.random()
        if r < 0.02:
            return self.rng.choice(EDGE_TEXTS)
        if r < 0.05:
            return self.rng.choice(CJK_TEXTS + RTL_TEXTS)
        if r < 0.07:
            return self.rng.choice(COMBINING_TEXTS + ZWJ_TEXTS)
        if r < 0.10:
            return self.rng.choice(EMOJI) + " " + self.rich_text()
        if r < 0.45:
            return self.rich_text()
        return self.sentence(3, 14)

    def long_text(self, lo: int = 300, hi: int = 1500) -> str:
        target = self.rng.randint(lo, hi)
        parts: list[str] = []
        n = 0
        while n < target:
            p = self.inline() if self.rng.random() < 0.25 else self.sentence(6, 20)
            parts.append(p)
            n += len(p) + 1
        return " ".join(parts)[:target]

    def title(self) -> str:
        r = self.rng.random()
        if r < 0.10:
            return self.rng.choice(["Ñ", "中", "🙂", "A", "Ω", "—", "ñ."])
        if r < 0.20:
            s = " ".join(self.words(14, 28))
            return (s[:1].upper() + s[1:])[: self.rng.randint(80, 180)]
        if r < 0.28:
            return self.rng.choice(CJK_TEXTS + RTL_TEXTS)[:40]
        s = " ".join(self.words(2, 5))
        return s[:1].upper() + s[1:]

    def maybe_delta(self, text: str):
        if self.rng.random() >= self.args.rich_delta_rate:
            return None
        ops: list[dict] = []
        if text:
            ops.append({"insert": text})
        ops.append({"attributes": {"bold": True}, "insert": self.rng.choice(EN_WORDS)})
        ops.append({"insert": "\n"})
        return canon(ops)

    def appearance(self) -> dict:
        a = {"fontScale": self.rng.choice([0.9, 1.1, 1.25, 1.45]),
             "textColorRole": self.rng.choice(["red", "blue", "green", "amber"])}
        if self.rng.random() < 0.5:
            a["backgroundRole"] = self.rng.choice(["yellow", "gray"])
        return a

    def code_lines(self, lang: str, n: int) -> list[str]:
        c = COMMENT_PREFIX.get(lang, "//")
        out: list[str] = []
        for _ in range(n):
            ind = self.rng.choice(["", "    ", "\t", "        "])
            ident = f"{self.rng.choice(['val', 'item', 'total', 'cfg', 'row', 'node'])}_{self.rng.randint(0, 999)}"
            fn = self.rng.choice(["compute", "parse", "render", "sync", "load", "save"])
            note = self.rng.choice(["Comprobar límites", "Ñandú: caso borde", "検証", "TODO: revisar", "ok 👍🏽"])
            kind = self.rng.randint(0, 3)
            if kind == 0:
                out.append(f"{ind}{ident} = {fn}({self.rng.randint(0, 99)}, \"{self.rng.choice(EN_WORDS)}\")  {c} {note}")
            elif kind == 1:
                out.append(f"{ind}if ({ident} > {self.rng.randint(0, 500)}) {{")
            elif kind == 2:
                out.append(f"{ind}}}")
            else:
                out.append(f"{ind}{c} {note}")
        return out

    def code_len(self) -> int:
        r = self.rng.random()
        if r < 0.75:
            return self.rng.randint(3, 40)
        if r < 0.90:
            return self.rng.randint(40, 120)
        return self.rng.randint(200, 260)

    def table_text(self, cols: int, rows: int) -> str:
        cells: list[str] = []
        for _ in range(cols * rows):
            r = self.rng.random()
            if r < 0.08:
                cells.append("")
            elif r < 0.12:
                cells.append(self.rng.choice(EMOJI) + " " + self.rng.choice(ES_WORDS))
            elif r < 0.14:
                cells.append('dato con "comillas" y \\ barra')
            else:
                cells.append(" ".join(self.words(1, 3)))
        return canon({"cells": cells, "cols": cols, "v": 1})

    # -- structured payloads -------------------------------------------------
    def database_payload(self) -> dict:
        rng = self.rng
        props = [
            {"id": "p_title", "name": "Nombre", "options": [], "type": "text"},
            {"id": "p_status", "name": "Estado", "options": ["Pendiente", "En curso", "Hecho"], "type": "select"},
            {"id": "p_tags", "name": "Etiquetas", "options": ["urgente", "idea", "ñandú"], "type": "multiSelect"},
            {"id": "p_points", "name": "Puntos", "options": [], "type": "number"},
            {"id": "p_date", "name": "Fecha", "options": [], "type": "date"},
            {"id": "p_done", "name": "Listo", "options": [], "type": "checkbox"},
            {"id": "p_url", "name": "Enlace", "options": [], "type": "url"},
        ]
        rows = []
        for _ in range(rng.randint(5, 25)):
            rows.append({"id": self.uuid(), "values": {
                "p_title": self.sentence(2, 6),
                "p_status": rng.choice(["Pendiente", "En curso", "Hecho"]),
                "p_tags": rng.sample(["urgente", "idea", "ñandú"], k=rng.randint(0, 2)),
                "p_points": rng.randint(0, 13),
                "p_date": f"2026-{rng.randint(1, 12):02d}-{rng.randint(1, 28):02d}",
                "p_done": rng.random() < 0.5,
                "p_url": f"https://example.com/item/{rng.randint(1, 999)}",
            }})
        v_table, v_board = self.uuid(), self.uuid()
        views = [
            {"id": v_table, "name": "Tabla", "type": "table",
             "sorts": [{"desc": True, "propertyId": "p_points"}],
             "visiblePropertyIds": ["p_title", "p_status", "p_points"]},
            {"id": v_board, "name": "Tablero", "type": "board", "groupByPropertyId": "p_status"},
        ]
        return {"activeViewId": v_table, "properties": props, "rows": rows,
                "schemaVersion": 6, "v": 6, "views": views}

    def kanban_payload(self) -> dict:
        rng = self.rng
        cols = [{"colorArgb": 0xFF000000 | rng.randrange(0xFFFFFF), "id": f"col_{k}", "title": t}
                for k, t in [("todo", "Por hacer"), ("doing", "En curso"), ("done", "Hecho")]]
        return {"columns": cols, "includeSimpleTodos": rng.random() < 0.5, "v": 1,
                "viewMode": rng.choice(["kanban", "list", "grid", "timeline"])}

    def task_payload(self) -> dict:
        rng = self.rng
        subtasks = [{"id": self.uuid(), "status": rng.choice(TASK_STATUSES), "title": self.sentence(2, 6)}
                    for _ in range(rng.randint(0, 3))]
        d: dict = {
            "blockedByTaskIds": [],
            "columnId": rng.choice(["col_todo", "col_doing", "col_done"]),
            "description": self.sentence(),
            "dueDate": f"2026-{rng.randint(1, 12):02d}-{rng.randint(1, 28):02d}",
            "estimatedMinutes": rng.choice([15, 30, 60, 90]),
            "priority": rng.choice(PRIORITIES),
            "status": rng.choice(TASK_STATUSES),
            "subtasks": subtasks,
            "tags": rng.sample(["trabajo", "casa", "ñandú", "urgente"], k=rng.randint(0, 2)),
            "title": self.sentence(2, 6).rstrip(".!?"),
            "v": 4,
        }
        return d

    def canvas_payload(self) -> dict:
        rng = self.rng
        nodes = []
        for i in range(rng.randint(3, 8)):
            nodes.append({
                "color": rng.choice(CANVAS_COLORS),
                "height": float(rng.choice([120, 160, 200])),
                "id": self.uuid(),
                "shapeType": rng.choice(CANVAS_SHAPES),
                "text": self.sentence(2, 8) if i % 2 == 0 else self.rich_text(),
                "type": "text" if i % 2 == 0 else "folioBlock",
                "width": float(rng.choice([180, 220, 260])),
                "x": round(rng.uniform(0, 800), 1),
                "y": round(rng.uniform(0, 600), 1),
            })
        edges = [{"fromNodeId": nodes[i]["id"], "id": self.uuid(), "style": "arrow",
                  "toNodeId": nodes[i + 1]["id"]} for i in range(len(nodes) - 1) if rng.random() < 0.7]
        return {"edges": edges, "nodes": nodes, "strokes": [],
                "viewportScale": 1.0, "viewportX": 0.0, "viewportY": 0.0}

    def drive_payload(self) -> dict:
        rng = self.rng
        folders = [{"id": self.uuid(), "name": self.rng.choice(["Facturas", "Fotos", "Notas"])}
                   for _ in range(rng.randint(1, 3))]
        entries = []
        for _ in range(rng.randint(3, 12)):
            n = self.next_file_no()
            ft = rng.choice(["file", "image", "video", "audio"])
            ext = {"file": "pdf", "image": "png", "video": "mp4", "audio": "mp3"}[ft]
            e = {"addedAtMs": 1767225600000 + rng.randint(0, 10**7),
                 "fileType": ft, "id": self.uuid(), "name": f"archivo-{n:03d}.{ext}",
                 "sizeBytes": rng.randint(1000, 5_000_000), "url": f"attachments/archivo-{n:03d}.{ext}"}
            if rng.random() < 0.7:
                e["folderId"] = rng.choice(folders)["id"]
            entries.append(e)
        return {"entries": entries, "folders": folders, "v": 1,
                "viewType": rng.choice(["grid", "list"])}

    def meeting_extra(self) -> dict:
        rng = self.rng
        e: dict = {"meetingNoteLanguage": rng.choice(["es", "en"]),
                   "meetingNoteProvider": rng.choice(["local", "quill_cloud"]),
                   "meetingNoteTitle": self.sentence(2, 6).rstrip(".!?")}
        if rng.random() < 0.2:
            e["meetingNoteTranscriptionEnabled"] = False
        if rng.random() < 0.5:
            e["meetingNoteChannelMeta"] = {"dualChannel": True, "micChunks": rng.randint(1, 400),
                                           "systemChunks": rng.randint(0, 400)}
        if rng.random() < 0.5:
            e["meetingNoteBookmarks"] = [
                {"id": self.uuid(), "label": self.sentence(2, 5), "timestampMs": rng.randint(0, 3_600_000),
                 "type": rng.choice(BOOKMARK_TYPES)} for _ in range(rng.randint(1, 4))]
        if rng.random() < 0.4:
            e["meetingNotePrepNotes"] = self.rich_text()
        if rng.random() < 0.4:
            e["meetingNoteMetricsSummary"] = {
                "longestMonologueWords": rng.randint(10, 400), "questionCount": rng.randint(0, 20),
                "speakerWordCounts": {"Ana": rng.randint(0, 900), "Luis": rng.randint(0, 900)},
                "totalWords": rng.randint(100, 5000), "wordsPerMinute": round(rng.uniform(80, 180), 1)}
        if rng.random() < 0.5:
            e["meetingNoteSummary"] = {
                "actionItems": [{"taskBlockId": None, "title": self.sentence(3, 8)}],
                "keyPoints": [self.sentence() for _ in range(2)],
                "narrative": self.rich_text()}
        if rng.random() < 0.2:
            e["meetingNoteAutoAssistEnabled"] = True
        return e

    # -- blocks ---------------------------------------------------------------
    def make_block(self, page_id: str, btype: str, depth: int = 0, nested: bool = False) -> dict:
        rng = self.rng
        blk: dict = {"id": self.bid(page_id), "type": btype}
        text = ""
        extra: dict = {}
        if btype in TEXT_TYPES:
            text = self.text_for()
            if rng.random() < self.args.appearance_rate:
                extra["appearance"] = self.appearance()
            delta = self.maybe_delta(text)
            if delta is not None:
                extra["richTextDeltaJson"] = delta
            if btype == "todo" and rng.random() < 0.4:
                extra["checked"] = rng.random() < 0.5
            if btype == "callout":
                extra["icon"] = rng.choice(EMOJI)
            if rng.random() < 0.003:
                extra["syncGroupId"] = self.uuid()
            if rng.random() < 0.004:
                extra["aiGenerated"] = True
        elif btype == "toggle":
            text = canon({"body": self.rich_text(), "title": self.sentence(2, 6), "v": 1})
            extra["expanded"] = rng.random() < 0.5
        elif btype == "code":
            lang = rng.choice(CODE_LANGS)
            text = "\n".join(self.code_lines(lang, self.code_len()))
            extra["codeLanguage"] = lang
            if rng.random() < 0.3:
                extra["codeWrap"] = rng.random() < 0.5
        elif btype == "mermaid":
            text = rng.choice(MERMAID)
        elif btype == "equation":
            text = rng.choice(EQUATIONS)
        elif btype == "image":
            text = f"attachments/img-{self.next_file_no():03d}.png"
            if rng.random() < 0.5:
                extra["imageWidth"] = rng.choice([0.2, 0.4, 0.6, 0.8])
        elif btype in ("file", "video", "audio"):
            ext = {"file": "pdf", "video": "mp4", "audio": "mp3"}[btype]
            text = self.sentence(2, 5).rstrip(".!?")
            extra["url"] = f"attachments/{btype}-{self.next_file_no():03d}.{ext}"
        elif btype == "bookmark":
            text = self.sentence(2, 5).rstrip(".!?")
            extra["url"] = f"https://example.com/articles/{rng.randint(1, 99999)}"
        elif btype == "embed":
            extra["url"] = f"https://example.com/embed/{rng.randint(1, 99999)}"
        elif btype == "meeting_note":
            extra["url"] = f"attachments/meeting-{self.next_file_no():03d}.wav"
            extra.update(self.meeting_extra())
        elif btype in ("toc", "breadcrumb", "divider"):
            text = ""
        elif btype == "child_page":
            text = rng.choice(self.all_page_ids)
        elif btype == "table":
            cols, rows = rng.randint(1, 30), rng.randint(1, 12)
            text = self.table_text(cols, rows)
        elif btype == "database":
            text = canon(self.database_payload())
        elif btype == "kanban":
            text = canon(self.kanban_payload())
        elif btype == "task":
            text = canon(self.task_payload())
        elif btype == "canvas":
            text = canon(self.canvas_payload())
        elif btype == "drive":
            text = canon(self.drive_payload())
        elif btype == "spotify":
            text = self.sentence(2, 5).rstrip(".!?")
            extra["url"] = f"https://example.com/spotify/{rng.randint(1, 9999)}"
        elif btype == "template_button":
            inner = [self.make_block(page_id, rng.choice(["paragraph", "h2", "todo"]), nested=True)
                     for _ in range(rng.randint(1, 3))]
            text = canon({"blocks": inner, "label": self.sentence(1, 3).rstrip(".!?"), "v": 1})
        elif btype == "column_list":
            columns = []
            for _ in range(rng.randint(2, 3)):
                cell = [self.make_block(page_id, rng.choice(NESTED_CHOICES), nested=True)
                        for _ in range(rng.randint(1, 3))]
                columns.append({"blocks": cell})
            text = canon({"columns": columns, "v": 2})
        else:
            raise ValueError(f"unknown block type {btype}")
        blk["text"] = text
        blk.update(extra)
        if depth > 0:
            blk["depth"] = depth
        return blk

    def fill_page(self, page_id: str, target: int, chooser, total: bool = True) -> list[dict]:
        """Create blocks until `target` (total blocks if total=True, else top-level items)."""
        blocks: list[dict] = []
        items = 0
        while (len(blocks) if total else items) < target:
            bt = chooser()
            blocks.append(self.make_block(page_id, bt))
            items += 1
            if bt == "toggle":
                for _ in range(self.rng.randint(1, 3)):
                    if total and len(blocks) >= target:
                        break
                    blocks.append(self.make_block(page_id, self.rng.choice(["paragraph", "bullet", "todo"]), depth=1))
        if total:
            return blocks[:target]
        return blocks

    def weighted(self, weights: dict):
        keys = list(weights)
        vals = [weights[k] for k in keys]
        return lambda: self.rng.choices(keys, weights=vals)[0]

    def gen_huge(self, page_id: str, target: int) -> list[dict]:
        seq = list(ALL_TYPES)  # guarantee every type appears, then weighted mix
        pick = self.weighted(MIX_WEIGHTS)

        def chooser():
            return seq.pop(0) if seq else pick()

        return self.fill_page(page_id, target, chooser)

    def gen_long(self, page_id: str, target: int) -> list[dict]:
        return [self._para_long(page_id) for _ in range(target)]

    def _para_long(self, page_id: str) -> dict:
        return {"id": self.bid(page_id), "type": "paragraph", "text": self.long_text()}

    def gen_deep(self, page_id: str, target: int) -> list[dict]:
        rng = self.rng
        blocks, depth = [], 0
        for _ in range(target):
            depth = max(0, min(6, depth + rng.choice([-3, -2, -1, 0, 1, 1])))
            blocks.append(self.make_block(page_id, rng.choice(["bullet", "numbered", "todo"]), depth=depth))
        return blocks

    def gen_code(self, page_id: str, target: int) -> list[dict]:
        blocks = []
        for _ in range(target):
            blocks.append(self.make_block(page_id, "code"))
        return blocks

    def gen_tables(self, page_id: str, target: int) -> list[dict]:
        blocks = []
        for _ in range(target):
            cols, rows = self.rng.randint(1, 30), self.rng.randint(1, 12)
            blocks.append({"id": self.bid(page_id), "type": "table", "text": self.table_text(cols, rows)})
        return blocks

    def gen_special(self, page_id: str, btype: str, per_type: int) -> list[dict]:
        return self.fill_page(page_id, per_type, lambda: btype, total=False)

    def gen_small(self, page_id: str) -> list[dict]:
        target = self.rng.randint(1, 60)
        pick = self.weighted(SMALL_WEIGHTS)
        return self.fill_page(page_id, target, pick)

    # -- tree ----------------------------------------------------------------
    def plan(self) -> list[dict]:
        a = self.args
        pages: list[dict] = []
        rng = self.rng

        def add(title, parent, kind="small", folder=False, special=None, emoji_ok=True):
            p = {
                "id": self.uuid(),
                "title": title,
                "parentId": parent["id"] if parent else None,
                "depth": (parent["depth"] + 1) if parent else 1,
                "isFolder": folder,
                "kind": kind,
                "special": special,
                "children": 0,
                "emoji": None,
                "trashedAt": None,
            }
            if emoji_ok and rng.random() < 0.4:
                p["emoji"] = rng.choice(EMOJI)
            if parent:
                parent["children"] += 1
            pages.append(p)
            return p

        # Fixed structure.
        chain = [add("Cadena de niveles", None, folder=True)]
        for _ in range(a.max_depth - 2):
            chain.append(add(self.title(), chain[-1], folder=True))
        chain.append(add("Nivel máximo", chain[-1], kind="small"))
        folder_big = [
            (add("Archivo 2024", None, folder=True), 120),
            (add("Bandeja de entrada", None, folder=True), 150),
            (add("Clientes", None, folder=True), 110),
        ]
        stress_root = add("Pruebas de estrés", None, folder=True)
        big = [
            add(f"Página de estrés: {a.huge_blocks} bloques mezclados", stress_root, kind="huge"),
            add(f"Párrafos largos ({a.long_blocks})", stress_root, kind="long"),
            add(f"Listas anidadas profundas ({a.deep_items})", stress_root, kind="deep"),
            add(f"Bloques de código ({a.code_blocks})", stress_root, kind="code"),
            add(f"Tablas ({a.tables})", stress_root, kind="tables"),
        ]
        gallery_root = add("Galería de bloques especiales", None, folder=True)
        specials = [add(f"Ejemplos: {t}", gallery_root, kind="special", special=t) for t in SPECIAL_TYPES]

        fixed = len(pages)
        small_total = a.pages - fixed
        if small_total < 0:
            sys.exit(f"--pages must be at least {fixed}")
        folder_candidates = [p for p in pages if p["isFolder"] and p["depth"] < a.max_depth]
        small_created = 0
        # Dedicated large folders first (100+ children each).
        for folder, n_children in folder_big:
            for _ in range(n_children):
                if small_created >= small_total:
                    break
                p = add(self.title(), folder)
                small_created += 1
                if rng.random() < 0.1 and p["depth"] < a.max_depth:
                    p["isFolder"] = True
                    folder_candidates.append(p)
        # Remaining small pages: mix of roots and nested folders up to max depth.
        while small_created < small_total:
            if rng.random() < 0.2 or not folder_candidates:
                parent = None
            else:
                parent = rng.choice(folder_candidates)
                if parent["depth"] >= a.max_depth:
                    parent = None
            p = add(self.title(), parent)
            small_created += 1
            if p["depth"] < a.max_depth and rng.random() < 0.10:
                p["isFolder"] = True
                folder_candidates.append(p)

        # Pages with properties/tags (about 2%), in the shape of PageProperty.toJson.
        for p in pages:
            if p["kind"] == "small" and rng.random() < 0.02:
                p["properties"] = [{"id": self.uuid(), "name": "Estado", "options": ["Activo", "Archivado"],
                                    "type": "select", "value": "Activo"}]
                p["tags"] = ["trabajo", "ñandú"]

        # Trashed leaves (kept in the tree; the app's trash keeps the page on disk).
        leaves = [p for p in pages if p["kind"] == "small" and p["children"] == 0 and p["parentId"] is not None]
        base = dt.datetime(2026, 1, 1, tzinfo=dt.timezone.utc)
        for p in rng.sample(leaves, k=min(6, len(leaves))):
            p["trashedAt"] = iso_ms(base + dt.timedelta(minutes=rng.randint(0, 500_000)))
        return pages

    def tree_json(self, pages: list[dict]) -> dict:
        tree: dict[str, list[str]] = {}
        for p in pages:
            tree.setdefault(p["parentId"] or "", []).append(p["id"])
        if self.args.corrupt_tree:
            all_ids = [p["id"] for p in pages]
            return {key: list(all_ids) for key in tree}
        return tree

    def page_meta(self, p: dict) -> dict:
        meta: dict = {"id": p["id"], "title": p["title"]}
        if p["emoji"]:
            meta["emoji"] = p["emoji"]
        if p["parentId"] is not None:
            meta["parentId"] = p["parentId"]
        if p["isFolder"]:
            meta["isFolder"] = True
        if p["trashedAt"]:
            meta["trashedAt"] = p["trashedAt"]
        if p.get("properties"):
            meta["properties"] = p["properties"]
        if p.get("tags"):
            meta["tags"] = p["tags"]
        return meta

    def blocks_for(self, p: dict) -> list[dict]:
        a = self.args
        pid = p["id"]
        kind = p["kind"]
        if kind == "huge":
            return self.gen_huge(pid, a.huge_blocks)
        if kind == "long":
            return self.gen_long(pid, a.long_blocks)
        if kind == "deep":
            return self.gen_deep(pid, a.deep_items)
        if kind == "code":
            return self.gen_code(pid, a.code_blocks)
        if kind == "tables":
            return self.gen_tables(pid, a.tables)
        if kind == "special":
            return self.gen_special(pid, p["special"], a.per_special)
        return self.gen_small(pid)


def write_repo(out: Path, gen: Generator, pages: list[dict], page_blocks: dict[str, list[dict]]) -> dict:
    tree = gen.tree_json(pages)
    (out / "tree.json").write_bytes(canon(tree).encode("utf-8"))
    total_bytes = 0
    largest = ("", 0)
    for p in pages:
        pdir = out / "pages" / p["id"][:2] / p["id"]
        pdir.mkdir(parents=True, exist_ok=True)
        meta = canon(gen.page_meta(p)).encode("utf-8")
        (pdir / "meta.json").write_bytes(meta)
        blocks = page_blocks[p["id"]]
        data = b""
        if blocks:
            data = ("\n".join(canon(b) for b in blocks) + "\n").encode("utf-8")
            (pdir / "blocks.jsonl").write_bytes(data)
        total_bytes += len(meta) + len(data)
        if len(blocks) > largest[1]:
            largest = (p["id"], len(blocks))
    vault = {
        "aiActiveChatIndex": 0,
        "displayName": f"Vault de estrés (seed {gen.args.seed})",
        "mcpReadablePageIds": sorted(p["id"] for p in pages[:8]),
        "syncClock": len(pages),
    }
    vdir = out / "vault"
    vdir.mkdir(exist_ok=True)
    vb = canon(vault).encode("utf-8")
    (vdir / "meta.json").write_bytes(vb)
    total_bytes += len(vb)
    return {"total_bytes": total_bytes, "largest": largest}


def parse_args(argv: list[str]) -> argparse.Namespace:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", default=str(DEFAULT_OUT), help="output repo/ directory (default: %(default)s)")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--pages", type=int, default=1200, help="total pages, including dedicated pages")
    ap.add_argument("--max-depth", type=int, default=5, help="maximum tree depth (root = 1)")
    ap.add_argument("--huge-blocks", type=int, default=10000)
    ap.add_argument("--long-blocks", type=int, default=2000)
    ap.add_argument("--deep-items", type=int, default=1000)
    ap.add_argument("--code-blocks", type=int, default=300)
    ap.add_argument("--tables", type=int, default=200)
    ap.add_argument("--per-special", type=int, default=60, help="top-level blocks per special-type page")
    ap.add_argument("--rich-delta-rate", type=float, default=0.02)
    ap.add_argument("--appearance-rate", type=float, default=0.03)
    ap.add_argument("--corrupt-tree", action="store_true",
                    help="write tree.json the buggy way: every parent key lists all page ids")
    return ap.parse_args(argv)


def main(argv: list[str]) -> int:
    args = parse_args(argv)
    if args.max_depth < 3:
        sys.exit("--max-depth must be >= 3")
    out = Path(os.path.abspath(args.out))
    check_output_path(out)
    t0 = time.time()
    gen = Generator(args)
    pages = gen.plan()
    gen.all_page_ids = [p["id"] for p in pages]
    page_blocks: dict[str, list[dict]] = {}
    for p in pages:
        page_blocks[p["id"]] = gen.blocks_for(p)
    gen_secs = time.time() - t0
    prepare_output(out)
    t1 = time.time()
    info = write_repo(out, gen, pages, page_blocks)
    write_secs = time.time() - t1

    counts: collections.Counter[str] = collections.Counter()
    n_blocks = 0
    for blocks in page_blocks.values():
        for b in blocks:
            counts[b["type"]] += 1
            n_blocks += 1
    print(f"wrote {out}")
    print(f"pages: {len(pages)}  top-level blocks: {n_blocks}  largest page: {info['largest'][1]} blocks")
    print(f"total size: {info['total_bytes'] / 1_000_000:.2f} MB  (content bytes, excluding tree.json)")
    print(f"generation: {gen_secs:.2f} s  write: {write_secs:.2f} s")
    print("blocks per type:")
    for t, n in sorted(counts.items(), key=lambda kv: -kv[1]):
        print(f"  {t:18s} {n}")
    missing = [t for t in ALL_TYPES if counts[t] < 50]
    if missing:
        print(f"WARNING: types below 50 occurrences: {missing}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
