package app.folio

import android.view.KeyEvent
import app.folio.ui.Shape

/**
 * The shortcuts of a keyboard, those of the computer (`crates/app/src/keymap.rs`), for a tablet, DeX or a phone with one. What is
 * written goes before: a key without Ctrl or Alt is never taken from the text, except Escape.
 */
fun Phone.key(e: KeyEvent): Boolean {
    val ctrl = e.isCtrlPressed || e.isMetaPressed
    val shift = e.isShiftPressed
    val alt = e.isAltPressed
    val code = e.keyCode
    if (e.action != KeyEvent.ACTION_DOWN || notebook == null) return false
    // Not again and again while it is held.
    val once = e.repeatCount == 0
    val p = page
    val l = p?.current?.takeIf { p.writable }
    fun go(f: () -> Unit): Boolean { if (once) f(); return true }
    fun mark(a: String): Boolean { if (l == null || l.row.kind == "code") return false; return go { p.wrap(l, a) } }
    return when {
        alt && !ctrl -> when (code) {
            KeyEvent.KEYCODE_DPAD_LEFT -> go { if (canGoBack) goBack() }
            KeyEvent.KEYCODE_DPAD_RIGHT -> go { if (canGoNext) goNext() }
            else -> false
        }
        code == KeyEvent.KEYCODE_ESCAPE && !ctrl -> when {
            palette -> go { palette = false }
            treeOpen -> go { treeOpen = false }
            p != null && p.chosen.isNotEmpty() -> go { p.chosen = emptySet() }
            p?.focus != null -> go { p.flush(); p.focus = null }
            quill.open && shape != Shape.Phone -> go { quill.hide() }
            else -> false
        }
        !ctrl || alt -> false
        shift -> when (code) {
            KeyEvent.KEYCODE_T -> go { if (writes) catching = true }
            KeyEvent.KEYCODE_H -> mark("==")
            KeyEvent.KEYCODE_L -> if (l == null || l.row.kind == "code") false else go { p.paint(l, true, PageState.lastInk) }
            KeyEvent.KEYCODE_S -> mark("~~")
            KeyEvent.KEYCODE_Z -> if (p != null && p.writable) { p.undo(true); true } else false
            KeyEvent.KEYCODE_TAB -> go { slideTab(-1) }
            else -> false
        }
        else -> when (code) {
            KeyEvent.KEYCODE_K -> go { if (place.framed || shape != Shape.Phone) palette = !palette else { home(); palette = true } }
            KeyEvent.KEYCODE_N -> go { if (writes) newPage(null) }
            KeyEvent.KEYCODE_J -> go { if (quill.open && shape != Shape.Phone) quill.hide() else quill.show() }
            KeyEvent.KEYCODE_COMMA -> go { if (place != Place.Settings) go(Place.Settings) }
            KeyEvent.KEYCODE_L -> if (secret) go { shut() } else false
            KeyEvent.KEYCODE_W -> (place as? Place.Page)?.let { at -> go { goBack(); closeTab(at.id) } } ?: false
            KeyEvent.KEYCODE_TAB -> go { slideTab(1) }
            KeyEvent.KEYCODE_B -> mark("**")
            KeyEvent.KEYCODE_I -> mark("*")
            KeyEvent.KEYCODE_E -> mark("`")
            KeyEvent.KEYCODE_D -> if (l == null) false else go { p.duplicate(setOf(l.id)) }
            // Of the page, not only of the line that is written.
            KeyEvent.KEYCODE_Z -> if (p != null && p.writable) { p.undo(false); true } else false
            KeyEvent.KEYCODE_Y -> if (p != null && p.writable) { p.undo(true); true } else false
            else -> false
        }
    }
}
