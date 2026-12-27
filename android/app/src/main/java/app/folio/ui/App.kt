package app.folio.ui

import android.Manifest
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.captionBar
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Place
import kotlinx.coroutines.delay

val Ease = CubicBezierEasing(.2f, .8f, .2f, 1f)

/** «Remove animations» of Android: things change, they do not move. */
@Composable
fun still(): Boolean {
    val c = LocalContext.current
    return remember { Settings.Global.getFloat(c.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f }
}

/** How one screen gives way to another. */
fun step(forward: Boolean, still: Boolean): ContentTransform {
    val way = if (forward) 1 else -1
    return if (still) fadeIn(tween(1)) togetherWith fadeOut(tween(1))
    else (slideInHorizontally(tween(300, easing = Ease)) { it / 4 * way } + fadeIn(tween(200))) togetherWith (slideOutHorizontally(tween(300, easing = Ease)) { -it / 8 * way } + fadeOut(tween(120)))
}

@Composable
fun App(phone: Phone) = CompositionLocalProvider(LocalPhone provides phone) { Everything(phone) }

@Composable
private fun Everything(phone: Phone) {
    BackHandler(phone.canGoBack) { phone.goBack() }
    val still = still()
    val shape = shapeNow()
    SideEffect { phone.shape = shape }
    // Before there is a notebook there is nothing to put at the side.
    val wide = shape != Shape.Phone && phone.notebook != null && phone.place !in BARE
    val side = wide && shape == Shape.Side
    val sideways = WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)
    CompositionLocalProvider(LocalShape provides if (wide) shape else Shape.Phone, LocalCrease provides creaseNow()) {
    // The bar of a window of DeX is over Folio: the tabs go in it, or it is left alone.
    Box(Modifier.fillMaxSize().background(if (wide) colors.chrome else colors.content).then(if (wide) Modifier.windowInsetsPadding(sideways) else Modifier.windowInsetsPadding(WindowInsets.captionBar)).droppedOn(phone)) {
        Column(Modifier.fillMaxSize()) {
        if (wide) Strip(phone)
        // The page is always the same one, whatever is around it: folding the screen loses neither its text nor its cursor.
        Row(Modifier.fillMaxWidth().weight(1f).then(if (wide) Modifier.consumeWindowInsets(WindowInsets.statusBars.union(WindowInsets.captionBar)) else Modifier).then(if (side) Modifier.consumeWindowInsets(WindowInsets.navigationBars) else Modifier)) {
        if (wide) Aside(phone, side && phone.likes.side)
        Box(Modifier.weight(1f).fillMaxHeight().background(colors.content)) {
        AnimatedContent(
            if (phone.place.framed) Place.Home else phone.place,
            transitionSpec = { step(phone.forward, still) },
            label = "place",
        ) { p ->
            when (p) {
                Place.Opening -> Box(Modifier.fillMaxSize(), Alignment.Center) { Glyph("leaf", null, size = 44.dp, tint = colors.accent) }
                Place.Welcome -> Welcome(phone)
                Place.SignIn -> SignIn(phone)
                Place.Notebooks -> Notebooks(phone)
                Place.Settings -> SettingsScreen(phone)
                Place.Bars -> BarsScreen(phone)
                Place.Arrange -> ArrangeScreen(phone)
                Place.Trash -> TrashScreen(phone)
                Place.Crews -> CrewsScreen(phone)
                Place.Cloud -> CloudScreen(phone)
                Place.Published -> PagesScreen(phone)
                Place.Copies -> CopiesScreen(phone)
                Place.Lockup -> LockupScreen(phone)
                Place.Synced -> SyncedScreen(phone)
                Place.Quill -> QuillSettings(phone)
                Place.QuillTasks -> QuillTasksScreen(phone)
                Place.CalLinks -> CalLinksScreen(phone)
                is Place.CalAccount -> CalAccountScreen(phone, p.id)
                Place.Links -> LinksScreen(phone)
                Place.Voices -> VoicesScreen(phone)
                is Place.Paper -> PaperScreen(phone, p)
                Place.Music -> MusicScreen(phone)
                Place.MusicSetup -> MusicSetupScreen(phone)
                Place.Player -> PlayerScreen(phone)
                is Place.Shelf -> ShelfScreen(phone, p.of)
                is Place.LinkChan -> LinkChanScreen(phone, p.id)
                Place.QuillApps -> QuillAppsScreen(phone)
                is Place.QuillApp -> QuillAppScreen(phone, p.id)
                Place.QuillUsage -> QuillUsageScreen(phone)
                Place.QuillWeb -> QuillWebScreen(phone)
                Place.QuillMemory -> MemoryScreen(phone)
                Place.Assistant -> AssistantSettings(phone)
                is Place.Canvas -> BoardScreen(phone, p)
                Place.Recording -> RecordScreen(phone)
                is Place.Meeting -> MeetingScreen(phone, p)
                Place.About -> AboutScreen(phone)
                Place.Licenses -> LicensesScreen(phone)
                Place.Ears -> EarsScreen(phone)
                is Place.Drive -> DriveScreen(phone, p)
                is Place.Data -> DataScreen(phone, p)
                is Place.Graph -> GraphScreen(phone)
                is Place.Kanban -> KanbanScreen(phone, p)
                else -> Frame(phone)
            }
        }
        if (wide) QuillButton(phone, Modifier.align(Alignment.BottomEnd))
        Going(phone, Modifier.align(Alignment.BottomCenter))
        if (wide && !side) QuillBeside(phone, Modifier.align(Alignment.CenterEnd), true)
        }
        if (side) QuillBeside(phone, Modifier, false)
        }
        if (side) Foot(phone)
        }
        if (wide) WidePalette(phone)
        if (!wide && phone.quill.open) QuillSheet(phone)
        if (phone.notebook != null && phone.place != Place.Opening) {
            if (phone.catching) CatchSheet(phone)
            if (phone.stencils) StencilSheet(phone)
            phone.meeting?.let { MeetingSheet(phone, it) }
        }
        // What it used is counted by now, and the ink is less.
        LaunchedEffect(phone.quill.talk.busy) { if (!phone.quill.talk.busy && phone.quill.talk.turns.isNotEmpty()) phone.quill.look() }
        phone.quill.pen?.let { PenSheet(phone, it) }
        phone.quill.asked?.let { CloudAsk(phone, it) }
        SharedSheet(phone)
        Doors(phone)
        PeopleSheets(phone)
        RenewSheet(phone.renew)
        FallOffer(phone)
        PagesSheets(phone)
        Here(phone)
        AskNotices(phone)
        HelpSheet(phone)
        Notice(phone, Modifier.align(Alignment.BottomCenter))
    }
    }
}

/** Where there is no notebook yet. */
private val BARE = setOf(Place.Opening, Place.Welcome, Place.SignIn)

/** The others see on which page this person is, and where they write. */
@Composable
private fun Here(phone: Phone) {
    if (phone.notebook == null || phone.people.read == 0) return
    val l = phone.page?.current
    LaunchedEffect(phone.place, l?.id, l?.cursor, phone.people.read, phone.noticesLooked) { delay(300); phone.tellHere(true) }
}

/** Android's own question, the first time there is a task to tell of. */
@Composable
private fun AskNotices(phone: Phone) {
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { phone.noticesAsked() }
    LaunchedEffect(phone.askNotices) { if (phone.askNotices && Build.VERSION.SDK_INT >= 33) ask.launch(Manifest.permission.POST_NOTIFICATIONS) }
}

@Composable
private fun Notice(phone: Phone, modifier: Modifier) {
    val said = phone.notice
    var last by remember { mutableStateOf("") }
    if (said != null) last = said
    LaunchedEffect(said) {
        if (said != null) {
            delay(4500)
            phone.notice = null
        }
    }
    AnimatedVisibility(said != null, modifier.navigationBarsPadding().imePadding().padding(bottom = 96.dp, start = 20.dp, end = 20.dp), slideInVertically { it / 2 } + fadeIn(), slideOutVertically { it / 2 } + fadeOut()) {
        val shape = RoundedCornerShape(16.dp)
        Text(last, Modifier.clip(shape).background(colors.raised).border(1.dp, colors.lineStrong, shape).padding(horizontal = 16.dp, vertical = 12.dp), colors.strong, style = MaterialTheme.typography.labelMedium)
    }
}
