package app.folio

import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.StaleObjectException
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import app.folio.core.tr
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.net.Socket
import java.time.LocalDate
import java.time.LocalDateTime
import java.util.UUID

/**
 * The whole way, touching the screen: an account on a real server, a notebook, a page, a task, and the app closed and
 * opened again. tools/ci/android.sh starts the server and brings the pictures.
 */
@RunWith(AndroidJUnit4::class)
class WholeTest {
    private val inst = InstrumentationRegistry.getInstrumentation()
    private val app: Context = inst.targetContext
    private val phone = UiDevice.getInstance(inst)
    private val server = "127.0.0.1:8787"

    private companion object {
        var fails = 0
    }

    private fun find(s: BySelector, ms: Long = 20_000): UiObject2 {
        val o = phone.wait(Until.findObject(s), ms)
        if (o == null) failed("not on the screen: $s")
        return o
    }

    /** Something of Home, which may be below what is seen, or above. */
    private fun seek(s: BySelector): UiObject2 {
        phone.wait(Until.findObject(s), 5000)?.let { return it }
        val (x, h) = phone.displayWidth / 2 to phone.displayHeight
        for (down in listOf(true, true, true, false, false, false)) {
            if (down) phone.swipe(x, h * 7 / 10, x, h * 3 / 10, 30) else phone.swipe(x, h * 4 / 10, x, h * 7 / 10, 30)
            phone.wait(Until.findObject(s), 1500)?.let { return it }
        }
        return find(s)
    }

    /** What there was instead: a picture, and what Android knows of the screen. */
    private fun failed(what: String): Nothing {
        snap("fail-${++fails}")
        phone.dumpWindowHierarchy(File(app.getExternalFilesDir(null), "fail-$fails.xml"))
        throw AssertionError(what)
    }

    /** A field by its label, which Compose gives to a child of it when it has something inside. */
    private fun field(label: String): UiObject2 {
        val until = System.currentTimeMillis() + 20_000
        val it = By.clazz("android.widget.EditText")
        while (System.currentTimeMillis() < until) {
            (phone.findObject(By.copy(it).desc(label)) ?: phone.findObject(By.copy(it).hasDescendant(By.desc(label))))?.let { f -> return f }
            Thread.sleep(200)
        }
        failed("no field on the screen: $label")
    }

    private fun tap(text: String) = touch(By.text(text))
    private fun press(label: String) = touch(By.desc(label))

    /** Found and drawn again before the finger comes: looked for once more. */
    private fun touch(by: BySelector) {
        repeat(5) {
            try {
                return find(by).click()
            } catch (e: StaleObjectException) {
                Thread.sleep(300)
            }
        }
        failed("never still: $by")
    }

    /** The bar comes up with the keyboard: touched on its way, the finger lands where it no longer is. */
    private fun still(label: String) = still(By.desc(label))

    private fun still(by: BySelector): UiObject2 {
        var was = find(by).visibleBounds
        repeat(20) {
            Thread.sleep(400)
            val o = find(by)
            if (o.visibleBounds == was) return o
            was = o.visibleBounds
        }
        failed("never still: $by")
    }

    private fun type(label: String, text: String) {
        val f = field(label)
        f.click()
        f.text = text
    }

    private fun snap(name: String) {
        phone.waitForIdle(1500)
        phone.takeScreenshot(File(app.getExternalFilesDir(null), "$name.png"))
    }

    private fun open() {
        // The screen that was there goes first: a touch meant for the new one could land on it.
        phone.pressHome()
        phone.wait(Until.gone(By.pkg(app.packageName)), 10_000)
        app.startActivity(app.packageManager.getLaunchIntentForPackage(app.packageName)!!.addFlags(Intent.FLAG_ACTIVITY_CLEAR_TASK or Intent.FLAG_ACTIVITY_NEW_TASK))
        phone.wait(Until.hasObject(By.pkg(app.packageName)), 20_000)
    }

    /** What the server would have mailed. By hand: Android does not let the app speak plain HTTP. */
    private fun code(mail: String): String = Socket("127.0.0.1", 8787).use { s ->
        s.getOutputStream().write("GET /dev/last-code?email=$mail HTTP/1.0\r\nHost: $server\r\n\r\n".toByteArray())
        val all = s.getInputStream().readBytes().decodeToString()
        Regex("\"code\":\"(\\d{8})\"").find(all)!!.groupValues[1]
    }

    @Test
    fun an_account_a_page_a_task_and_back() {
        // Android's question would come over the tasks as soon as there is one at a time.
        if (Build.VERSION.SDK_INT >= 33) inst.uiAutomation.grantRuntimePermission(app.packageName, android.Manifest.permission.POST_NOTIFICATIONS)
        val mail = "ana-${UUID.randomUUID().toString().take(8)}@example.com"
        val password = UUID.randomUUID().toString()
        open()
        // The core's words, once the app has set the language.
        find(By.text("Folio"))
        snap("1-welcome")

        tap(tr("mobile-welcome-in"))
        type(tr("mobile-email"), mail)
        tap(tr("mobile-server-own"))
        type(tr("mobile-server-address"), "http://$server")
        snap("2-sign-in")
        tap(tr("mobile-continue"))
        find(By.text(tr("mobile-code-title")))
        type(tr("mobile-code"), code(mail))
        find(By.text(tr("mobile-create-title")))
        type(tr("mobile-password"), password)
        type(tr("mobile-password-again"), password)
        tap(tr("mobile-continue"))
        find(By.text(tr("mobile-key-title")))
        tap(tr("mobile-key-saved"))

        tap(tr("mobile-notebook-new"))
        type(tr("mobile-notebook-name"), "Casa")
        // The sheet goes up with the keyboard.
        still(By.text(tr("mobile-welcome-new"))).click()
        // It comes with a page that welcomes.
        seek(By.text(tr("shell-home-keep-writing")))
        snap("3-home")

        press(tr("mobile-new"))
        tap(tr("mobile-new-page"))
        type(tr("mobile-title-hint"), "Compra")
        press(tr("mobile-block-add"))
        type(tr("mobile-write-hint"), "# Fruta")
        // The keyboard itself: Enter makes another line, Backspace joins them again.
        phone.pressEnter()
        field(tr("mobile-write-hint"))
        phone.waitForIdle(1500)
        inst.sendStringSync("- manzanas")
        phone.pressEnter()
        phone.waitForIdle(1500)
        inst.sendStringSync("peras")
        snap("4-page")
        find(By.text("peras"))
        press(tr("mobile-keyboard-hide"))
        // The marks are gone, and what is left is a list.
        find(By.text("manzanas"))
        press(tr("mobile-back"))
        seek(By.text("Compra"))

        press(tr("mobile-new"))
        tap(tr("mobile-new-task"))
        type(tr("mobile-new-task"), "Llamar hoy a las 23:58")
        // What it understood is seen before keeping it.
        find(By.textContains("23:58").clazz("android.widget.TextView"))
        snap("5-catch")
        tap(tr("mobile-keep-task"))
        seek(By.text("Llamar"))
        snap("5-home")
        tap(tr("mobile-tasks"))
        find(By.text(tr("mobile-tasks-board")))
        snap("6-tasks")
        press("Llamar")
        // Compose gives its name to a child of the box.
        find(By.checked(true).hasDescendant(By.desc("Llamar")))

        tap(tr("mobile-calendar"))
        // The section comes sliding, and its button with it.
        still(tr("mobile-event-new")).click()
        type(tr("cal-sheet-title-placeholder"), "Dentista")
        tap(tr("mobile-event-keep"))
        find(By.textContains("Dentista"))
        snap("6-calendar")

        // Up to date with the server, as the settings say.
        press(tr("mobile-settings"))
        find(By.text(tr("mobile-sync-done")), 40_000)
        snap("6-settings")
        press(tr("mobile-back"))

        // Pulled down from above, or from its button.
        press(tr("mobile-search"))
        type(tr("mobile-search"), "manzanas")
        find(By.textContains("manzanas").clazz("android.widget.TextView"))
        snap("7-search")
        phone.pressBack()
        phone.waitForIdle(1000)
        if (phone.hasObject(By.desc(tr("mobile-clear")))) phone.pressBack()

        press(tr("mobile-pages"))
        find(By.text("Compra"))
        snap("8-pages")
        tap("Compra")
        find(By.text("peras"))

        // A block slid is chosen; held, it has its menu.
        val line = find(By.text("peras")).visibleBounds
        phone.swipe(line.left + 40, line.centerY(), line.left + 700, line.centerY(), 12)
        find(By.text(tr("mobile-search-hint")))
        snap("8-tree")
        phone.pressBack()
        assertTrue(phone.wait(Until.gone(By.text(tr("mobile-search-hint"))), 10_000))
        phone.swipe(line.left + 600, line.centerY(), line.left + 180, line.centerY(), 12)
        find(By.text(tr("mobile-choose-all")))
        snap("8-chosen")
        tap(tr("mobile-done"))
        find(By.text("peras")).longClick()
        find(By.text(tr("mobile-copy-link")))
        snap("8-menu")
        phone.pressBack()

        // A canvas drawn on with a finger.
        press(tr("mobile-block-add"))
        still(tr("mobile-insert")).click()
        type(tr("mobile-insert"), tr("mobile-kind-canvas"))
        still(By.text(tr("mobile-kind-canvas")).clazz("android.widget.TextView")).click()
        val canvas = find(By.desc(tr("mobile-canvas-full"))).let { phone.displayWidth to phone.displayHeight }
        phone.waitForIdle(1000)
        phone.swipe(canvas.first / 4, canvas.second / 3, canvas.first * 3 / 4, canvas.second / 2, 20)
        assertTrue(phone.wait(Until.hasObject(By.enabled(true).clickable(true).hasDescendant(By.desc(tr("mobile-undo")))), 10_000))
        snap("8-canvas")
        press(tr("mobile-canvas-full"))
        // Android itself explains, the first time, how to leave a full screen.
        phone.wait(Until.findObject(By.res("android", "ok")), 4000)?.click()
        find(By.desc(tr("mobile-canvas-full-exit")))
        snap("8-canvas-full")
        press(tr("mobile-canvas-full-exit"))
        find(By.desc(tr("mobile-canvas-full")))
        press(tr("mobile-back"))
        find(By.desc(tr("mobile-canvas-open")))
        snap("8-canvas-page")

        open()
        seek(By.text("Compra"))
        tap("Compra")
        find(By.text("peras"))
        snap("9-again")
    }

    /** A task at a time, told by the phone with the app out of the way; touching it opens its page. */
    @Test
    fun a_task_is_told_at_its_time() {
        if (Build.VERSION.SDK_INT >= 33) inst.uiAutomation.grantRuntimePermission(app.packageName, android.Manifest.permission.POST_NOTIFICATIONS)
        val folio = app.applicationContext as FolioPhone
        open()
        val text = "Regar ${UUID.randomUUID().toString().take(6)}"
        val nb = runBlocking {
            withContext(folio.calls) {
                val n = folio.folio.openLast() ?: folio.folio.createNotebook("Avisos")
                val at = LocalDateTime.now().plusMinutes(1).withSecond(0)
                val page = n.createPage(null, "Plantas")
                n.add(page, null, "task", text, "%sT%02d:%02d".format(at.toLocalDate(), at.hour, at.minute), UUID.randomUUID().toString())
                folio.reminders.plan(n)
                n
            }
        }
        assertTrue(nb.reminders(LocalDate.now().toString()).any { it.text == text })
        phone.pressHome()
        phone.openNotification()
        find(By.text(text), 90_000)
        snap("10-notice")
        tap(text)
        find(By.text("Plantas"))
        snap("11-from-notice")
    }

    /** The microphone, with the app out of the way: Android's own notice goes on and stops it, and the audio is in the notebook. */
    @Test
    fun a_meeting_is_recorded() {
        for (p in listOfNotNull(android.Manifest.permission.RECORD_AUDIO, if (Build.VERSION.SDK_INT >= 33) android.Manifest.permission.POST_NOTIFICATIONS else null)) inst.uiAutomation.grantRuntimePermission(app.packageName, p)
        val folio = app.applicationContext as FolioPhone
        val nb = runBlocking { withContext(folio.calls) { folio.folio.openLast() ?: folio.folio.createNotebook("Reuniones") } }
        open()
        tap(tr("mobile-meetings"))
        tap(tr("mobile-record"))
        tap(tr("mobile-meet-start"))
        val going = System.currentTimeMillis() + 20_000
        while ((folio.meets.now?.elapsedMs ?: 0) < 2000) { if (System.currentTimeMillis() > going) failed("it does not record: ${folio.meets.now}"); Thread.sleep(100) }
        snap("12-recording")
        phone.pressHome()
        val left = folio.meets.now!!.elapsedMs
        Thread.sleep(4000)
        assertTrue("it goes on: $left ${folio.meets.now}", folio.meets.now!!.elapsedMs > left + 2500)
        phone.openNotification()
        find(By.text(tr("mobile-recording")))
        snap("13-recording-notice")
        phone.pressBack()
        app.startActivity(Intent(MainActivity.MEETING).setClass(app, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP))
        press(tr("mobile-record-stop"))
        find(By.text(tr("mobile-meeting")))
        press(tr("mobile-meet-play"))
        snap("14-meeting")
        val m = runBlocking { withContext(folio.calls) { nb.meetings() } }.first()
        assertTrue("$m", m.durationMs > 5000)
    }
}
