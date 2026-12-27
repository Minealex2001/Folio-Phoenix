package app.folio

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.CalendarContract.Attendees
import android.provider.CalendarContract.Calendars
import android.provider.CalendarContract.Events
import android.provider.CalendarContract.Instances
import app.folio.core.DeviceCalendar
import app.folio.core.DeviceEvent

/** The calendars the phone already has, with whatever accounts the person added to it. They are only read. */
object Diary {
    const val MAY = Manifest.permission.READ_CALENDAR
    private const val DAY = 86_400_000L

    fun may(c: Context) = c.checkSelfPermission(MAY) == PackageManager.PERMISSION_GRANTED

    fun calendars(c: Context): List<DeviceCalendar> = buildList {
        c.contentResolver.query(Calendars.CONTENT_URI, arrayOf(Calendars._ID, Calendars.CALENDAR_DISPLAY_NAME, Calendars.ACCOUNT_NAME, Calendars.CALENDAR_COLOR), null, null, Calendars._ID)?.use { r ->
            while (r.moveToNext()) add(DeviceCalendar(r.getString(0), r.getString(1).orEmpty(), r.getString(2).orEmpty(), "#%06X".format(r.getInt(3) and 0xFFFFFF)))
        }
    }

    /** What there is in one of them, each time of what repeats by itself. [back] and [ahead]: days from now. */
    fun events(c: Context, calendar: String, back: Long, ahead: Long): List<DeviceEvent> {
        val now = System.currentTimeMillis()
        val people = HashMap<Long, MutableList<String>>()
        val out = ArrayList<DeviceEvent>()
        val within: Uri = Instances.CONTENT_URI.buildUpon().appendPath("${now - back * DAY}").appendPath("${now + ahead * DAY}").build()
        val what = arrayOf(Instances.EVENT_ID, Instances.BEGIN, Instances.END, Instances.TITLE, Instances.DESCRIPTION, Instances.EVENT_LOCATION, Instances.ALL_DAY, Instances.STATUS)
        c.contentResolver.query(Attendees.CONTENT_URI, arrayOf(Attendees.EVENT_ID, Attendees.ATTENDEE_NAME, Attendees.ATTENDEE_EMAIL), "${Events.CALENDAR_ID} = ?", arrayOf(calendar), null)?.use { r ->
            while (r.moveToNext()) {
                val name = r.getString(1)?.ifBlank { null } ?: r.getString(2)?.ifBlank { null } ?: continue
                people.getOrPut(r.getLong(0)) { mutableListOf() }.let { if (name !in it) it += name }
            }
        }
        c.contentResolver.query(within, what, "${Instances.CALENDAR_ID} = ?", arrayOf(calendar), Instances.BEGIN)?.use { r ->
            while (r.moveToNext()) {
                if (r.getInt(7) == Events.STATUS_CANCELED) continue
                val id = r.getLong(0)
                out += DeviceEvent("$id@${r.getLong(1)}", r.getString(3).orEmpty(), r.getString(4).orEmpty(), r.getString(5).orEmpty(), r.getLong(1), r.getLong(2), r.getInt(6) != 0, people[id].orEmpty())
            }
        } ?: error("the phone did not give its calendar")
        return out
    }
}
