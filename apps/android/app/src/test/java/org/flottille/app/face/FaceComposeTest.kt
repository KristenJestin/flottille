package org.flottille.app.face

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.runBlocking
import org.flottille.core.BotReaction
import org.flottille.core.FaceDrawing
import org.flottille.core.FaceLife
import org.flottille.core.FaceLook
import org.flottille.core.FaceTick
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The system's animation scale, which a test turns down as a user does. */
private class Scale : MotionDurationScale {
    override var scaleFactor by mutableFloatStateOf(1f)
}

/**
 * What the face composable claims (#2027): a frame of it draws the face and recomposes nothing
 * around it, a face at rest or out of sight asks for nothing, its timer goes with it, and with the
 * system's animations off it is a still.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class FaceComposeTest {
    private val scale = Scale()

    @get:Rule
    val rule = createComposeRule(effectContext = scale)

    private val ticks = mutableListOf<FaceTick>()
    private val drawings get() = ticks.mapNotNull { it.drawing }

    private fun advance(seconds: Double) {
        repeat((seconds * 1000 / 16).toInt()) { rule.mainClock.advanceTimeByFrame() }
    }

    /** What a drawing fills, to compare two of them. */
    private fun filled(drawing: FaceDrawing?) = drawing!!.fills.map { fill -> fill.colour to fill.outlines.map { it.toList() } }

    @Test
    fun a_frame_of_the_face_recomposes_neither_its_row_nor_its_list() {
        var list = 0
        var row = 0
        rule.mainClock.autoAdvance = false
        rule.setContent {
            CompositionLocalProvider(LocalFaceTicks provides { _, tick -> ticks += tick }) {
                SideEffect { list += 1 }
                LazyColumn {
                    item {
                        SideEffect { row += 1 }
                        Row { Face("page", FaceLook("dome", "teal"), "busy", 22.dp) }
                    }
                }
            }
        }
        advance(0.2)
        val (lists, rows, drawn) = Triple(list, row, drawings.size)
        advance(3.0)
        // A face that talks to itself moves nearly all the time: thirty a second at most (#2426).
        assertTrue("the face drew its frames: ${drawings.size - drawn}", drawings.size - drawn in 60..91)
        assertEquals("the list was not composed again", lists, list)
        assertEquals("the row was not composed again", rows, row)
    }

    @Test
    fun a_slow_act_is_drawn_fifteen_times_a_second() {
        rule.mainClock.autoAdvance = false
        rule.setContent {
            CompositionLocalProvider(LocalFaceTicks provides { _, tick -> ticks += tick }) {
                Face("page", FaceLook("dome", "teal"), "waiting", 36.dp)
            }
        }
        advance(30.0)
        // Of the ticks a slow move asked for, none came sooner than two after: 30 s hold 450 of them.
        val slow = ticks.count { it.moves && it.atEase }
        assertTrue("$slow slow ticks in 30 s", slow in 30..450)
    }

    @Test
    fun the_faces_of_one_bot_do_the_same_at_the_same_moment() {
        val row = mutableListOf<FaceTick>()
        val page = mutableListOf<FaceTick>()
        var opened by mutableStateOf(false)
        var expression by mutableStateOf("awake")
        val look = FaceLook("dome", "blue")
        rule.mainClock.autoAdvance = false
        rule.setContent {
            Row {
                CompositionLocalProvider(LocalFaceTicks provides { _, tick -> row += tick }) { Face("bot", look, expression, 22.dp) }
                if (opened) {
                    CompositionLocalProvider(LocalFaceTicks provides { _, tick -> page += tick }) { Face("bot", look, expression, 40.dp) }
                }
            }
        }
        advance(12.0)
        // One that comes into sight joins what the other does.
        opened = true
        Snapshot.sendApplyNotifications()
        advance(0.2)
        for (state in listOf("awake", "busy")) {
            expression = state
            Snapshot.sendApplyNotifications()
            advance(0.1)
            row.clear()
            page.clear()
            advance(10.0)
            assertTrue("they live: ${row.size}", row.size > 30)
            assertEquals("drawn on the same frames", row.size, page.size)
            // Their blinks and their acts do not depend on their sizes.
            assertEquals(row.map { it.next to it.moves }, page.map { it.next to it.moves })
        }
    }

    @Test
    fun an_offline_face_asks_for_no_frame() {
        rule.mainClock.autoAdvance = false
        rule.setContent {
            CompositionLocalProvider(LocalFaceTicks provides { _, tick -> ticks += tick }) {
                Face("row", FaceLook("egg", "blue"), "offline", 22.dp)
            }
        }
        advance(0.1)
        val asked = ticks.size
        advance(20.0)
        assertEquals("nothing asked again while it is offline", asked, ticks.size)
    }

    @Test
    fun a_still_face_wakes_for_its_blinks_and_its_timer_goes_with_its_row() {
        var shown by mutableStateOf(true)
        rule.mainClock.autoAdvance = false
        rule.setContent {
            CompositionLocalProvider(LocalFaceTicks provides { _, tick -> ticks += tick }) {
                if (shown) Face("row", FaceLook("hexagon", "purple"), "awake", 22.dp)
            }
        }
        advance(12.0)
        assertTrue("it blinked or glanced: ${drawings.size}", drawings.size > 5)
        shown = false
        Snapshot.sendApplyNotifications()
        advance(0.1)
        val asked = ticks.size
        advance(20.0)
        assertEquals("its timer left with it", asked, ticks.size)
    }

    @Test
    fun a_face_out_of_sight_asks_for_nothing() {
        val scroll = ScrollState(0)
        var inFront by mutableStateOf(true)
        rule.mainClock.autoAdvance = false
        rule.setContent {
            CompositionLocalProvider(LocalFaceTicks provides { _, tick -> ticks += tick }, LocalInSight provides inFront) {
                Column(Modifier.height(400.dp).verticalScroll(scroll)) {
                    Face("row", FaceLook("dome", "teal", top = "cat"), "busy", 22.dp)
                    Spacer(Modifier.height(2000.dp))
                }
            }
        }
        fun asks(seconds: Double): Int {
            // Laid out again, then composed with where that put the face.
            repeat(2) {
                Snapshot.sendApplyNotifications()
                rule.waitForIdle()
                advance(0.1)
            }
            val before = ticks.size
            advance(seconds)
            return ticks.size - before
        }
        assertTrue("it lives in sight", asks(3.0) > 30)
        rule.runOnIdle { runBlocking { scroll.scrollTo(600) } }
        assertEquals("scrolled away", 0, asks(10.0))
        rule.runOnIdle { runBlocking { scroll.scrollTo(0) } }
        asks(8.0).let { assertTrue("and back, once its next act comes: $it", it > 30) }
        inFront = false
        assertEquals("on a page behind another", 0, asks(10.0))
        inFront = true
        asks(8.0).let { assertTrue("and back, once its next act comes: $it", it > 30) }
    }

    @Test
    fun with_the_systems_animations_off_a_face_is_a_still() {
        var expression by mutableStateOf("busy")
        val look = FaceLook("pill", "green")
        rule.mainClock.autoAdvance = false
        rule.setContent {
            CompositionLocalProvider(LocalFaceTicks provides { _, tick -> ticks += tick }) { Face("page", look, expression, 22.dp) }
        }
        advance(1.0)
        assertTrue("it lives", drawings.size > 15)

        // Turned off while it lives: it stops, on its expression at rest.
        fun rest(said: String) = filled(FaceLife("another", said, look).tick(22f, 0.0, still = true, has = 0).drawing)
        scale.scaleFactor = 0f
        Snapshot.sendApplyNotifications()
        advance(0.1)
        val asked = ticks.size
        assertEquals(rest("busy"), filled(drawings.last()))
        advance(5.0)
        assertEquals("no frame while still", asked, ticks.size)

        // A change jumps.
        expression = "asking"
        Snapshot.sendApplyNotifications()
        advance(0.1)
        assertEquals(rest("asking"), filled(drawings.last()))
        val after = ticks.size
        advance(3.0)
        assertEquals(after, ticks.size)
    }

    @Test
    fun a_reaction_plays_once_and_one_of_before_does_not() {
        var reaction by mutableStateOf<BotReaction?>(BotReaction(error = false, nth = 1))
        var expression by mutableStateOf("awake")
        var inFront by mutableStateOf(true)
        val look = FaceLook("pill", "green", true)
        // Stills, so that what it shows is one drawing and nothing of an act.
        scale.scaleFactor = 0f
        rule.mainClock.autoAdvance = false
        rule.setContent {
            CompositionLocalProvider(LocalFaceTicks provides { _, tick -> ticks += tick }, LocalInSight provides inFront) {
                Face("row", look, expression, 22.dp, reaction = reaction)
            }
        }
        fun rest(said: String) = filled(FaceLife("another", said, look).tick(22f, 0.0, still = true, has = 0).drawing)
        fun shows(said: String, why: String) {
            Snapshot.sendApplyNotifications()
            advance(0.1)
            assertEquals(why, rest(said), filled(drawings.last()))
        }
        shows("awake", "what came before it is not played")

        reaction = BotReaction(error = true, nth = 2)
        shows("error", "it plays as it comes")
        advance(10.0)
        shows("awake", "then leaves what the bot does")
        val played = drawings.size
        expression = "busy"
        shows("busy", "a new state")
        expression = "awake"
        shows("awake", "does not play it again")
        assertEquals(played + 2, drawings.size)

        // One that comes while the face is out of sight is not played as it is seen again.
        inFront = false
        shows("awake", "nothing is drawn out of sight")
        reaction = BotReaction(error = true, nth = 3)
        shows("awake", "nor does it play there")
        inFront = true
        shows("awake", "and it is not played later")
        reaction = BotReaction(error = false, nth = 4)
        shows("done", "the next one plays")

        // Never over a bot that is off.
        expression = "offline"
        shows("offline", "off")
        reaction = BotReaction(error = true, nth = 5)
        shows("offline", "nothing plays over it")
    }
}
