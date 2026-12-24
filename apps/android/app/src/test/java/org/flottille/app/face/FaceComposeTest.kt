package org.flottille.app.face

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.junit4.createComposeRule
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
 * around it, a face at rest asks for no frame, its timer goes with it, and with the system's
 * animations off it is a still.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class FaceComposeTest {
    private val scale = Scale()

    @get:Rule
    val rule = createComposeRule(effectContext = scale)

    private val drawings = mutableListOf<Drawing>()

    private fun advance(seconds: Double) {
        repeat((seconds * 1000 / 16).toInt()) { rule.mainClock.advanceTimeByFrame() }
    }

    @Test
    fun a_frame_of_the_face_recomposes_neither_its_row_nor_its_list() {
        var list = 0
        var row = 0
        rule.mainClock.autoAdvance = false
        rule.setContent {
            CompositionLocalProvider(LocalFaceFrames provides { drawings += it }) {
                SideEffect { list += 1 }
                LazyColumn {
                    item {
                        SideEffect { row += 1 }
                        Row {
                            Face("page", Head.Dome, Color(0xFF39C5BB), Expression.Busy)
                        }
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
    fun the_faces_of_one_bot_do_the_same_at_the_same_moment() {
        val row = mutableListOf<Drawing>()
        val page = mutableListOf<Drawing>()
        var opened by mutableStateOf(false)
        var expression by mutableStateOf(Expression.Awake)
        rule.mainClock.autoAdvance = false
        rule.setContent {
            Row {
                CompositionLocalProvider(LocalFaceFrames provides { row += it }) {
                    Face("bot", Head.Dome, Color(0xFF4F8CF7), expression, size = FaceSize.Small)
                }
                if (opened) {
                    CompositionLocalProvider(LocalFaceFrames provides { page += it }) {
                        Face("bot", Head.Dome, Color(0xFF4F8CF7), expression, size = FaceSize.Medium)
                    }
                }
            }
        }
        advance(12.0)
        // One that comes into sight joins what the other does.
        opened = true
        Snapshot.sendApplyNotifications()
        advance(0.2)
        for (state in listOf(Expression.Awake, Expression.Busy)) {
            expression = state
            Snapshot.sendApplyNotifications()
            advance(0.1)
            row.clear()
            page.clear()
            advance(10.0)
            assertTrue("they live: ${row.size}", row.size > 30)
            assertEquals("drawn on the same frames", row.size, page.size)
            // Their blinks do not depend on their sizes.
            assertEquals(row.map { it.blink }, page.map { it.blink })
        }
    }

    @Test
    fun an_offline_face_asks_for_no_frame() {
        rule.mainClock.autoAdvance = false
        rule.setContent {
            CompositionLocalProvider(LocalFaceFrames provides { drawings += it }) {
                Face("row", Head.Egg, Color(0xFF4F8CF7), Expression.Offline)
            }
        }
        advance(0.1)
        val drawn = drawings.size
        advance(20.0)
        assertEquals("nothing drawn again while it is offline", drawn, drawings.size)
    }

    @Test
    fun a_still_face_wakes_for_its_blinks_and_its_timer_goes_with_its_row() {
        var shown by mutableStateOf(true)
        rule.mainClock.autoAdvance = false
        rule.setContent {
            CompositionLocalProvider(LocalFaceFrames provides { drawings += it }) {
                if (shown) Face("row", Head.Hexagon, Color(0xFFA371F7), Expression.Awake)
            }
        }
        advance(12.0)
        assertTrue("it blinked or glanced: ${drawings.size}", drawings.size > 5)
        assertTrue("it blinked", drawings.any { it.blink > 0.5 })
        shown = false
        Snapshot.sendApplyNotifications()
        advance(0.1)
        val drawn = drawings.size
        advance(20.0)
        assertEquals("its timer left with it", drawn, drawings.size)
    }

    @Test
    fun with_the_systems_animations_off_a_face_is_a_still() {
        var expression by mutableStateOf(Expression.Busy)
        rule.mainClock.autoAdvance = false
        rule.setContent {
            CompositionLocalProvider(LocalFaceFrames provides { drawings += it }) {
                Face("page", Head.Pill, Color(0xFF57AB5A), expression)
            }
        }
        advance(1.0)
        assertTrue("it lives", drawings.size > 15)

        // Turned off while it lives: it stops, on its expression at rest.
        scale.scaleFactor = 0f
        Snapshot.sendApplyNotifications()
        advance(0.1)
        val drawn = drawings.size
        val rest = Life(1, Expression.Busy, Head.Pill, doubleArrayOf(87.0, 171.0, 90.0), FaceSize.Small).draw(0.0, true)
        assertEquals(0.0, drawings.last().blink, 0.0)
        assertEquals(rest.roll, drawings.last().roll, 1e-9)
        advance(5.0)
        assertEquals("no frame while still", drawn, drawings.size)

        // A change jumps.
        expression = Expression.Asking
        Snapshot.sendApplyNotifications()
        advance(0.1)
        rule.onNode(SemanticsMatcher.expectValue(FaceExpressionKey, "Asking")).assertExists()
        assertTrue("a frame of the change", drawings.size > drawn)
        val asking = Life(1, Expression.Asking, Head.Pill, doubleArrayOf(87.0, 171.0, 90.0), FaceSize.Small).draw(0.0, true)
        assertEquals("not a blink", 0.0, drawings.last().blink, 0.0)
        assertEquals(asking.roll, drawings.last().roll, 1e-9)
        val after = drawings.size
        advance(3.0)
        assertEquals(after, drawings.size)
    }

    @Test
    fun a_reaction_plays_once_and_one_of_before_does_not() {
        var reaction by mutableStateOf<Reaction?>(Reaction(error = false, nth = 1))
        rule.mainClock.autoAdvance = false
        rule.setContent {
            CompositionLocalProvider(LocalFaceFrames provides { drawings += it }) {
                Face("row", Head.Pill, Color(0xFF57AB5A), Expression.Offline, reaction = reaction)
            }
        }
        advance(2.0)
        val still = drawings.size
        advance(5.0)
        assertEquals("what came before it is not played", still, drawings.size)
        reaction = Reaction(error = true, nth = 2)
        Snapshot.sendApplyNotifications()
        advance(5.0)
        assertEquals("nor over a bot that is off", still, drawings.size)
    }
}
