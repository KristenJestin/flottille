package org.flottille.app.face

import kotlin.math.abs
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The phone's face is the window's (`crates/flottille-window/src/face`, #2027): its heads, its
 * expressions, its timing and its life, drawn from the same numbers. The window's own scenarios,
 * played on the phone's model, and what the window draws, drawn the same here.
 */
class FaceModelTest {
    private val teal = doubleArrayOf(57.0, 197.0, 187.0)
    private val sizes = FaceSize.entries

    /** What of [drawing] is drawn outside its head, if anything, as the window's test says it. */
    private fun outside(drawing: Drawing): String? {
        for (eye in drawing.eyes) {
            eye.firstOrNull { !inside(it, drawing.head) }?.let { return "an eye at $it" }
        }
        for ((points, _, eye) in drawing.glints) {
            points.firstOrNull { !inside(it, drawing.eyes[eye]) }?.let { return "a glint at $it" }
        }
        return null
    }

    @Test
    fun the_heads_are_the_cores_in_its_order() {
        assertEquals(
            listOf("squircle", "dome", "pill", "circle", "hexagon", "tv", "bean", "egg", "eared", "cloud"),
            Head.entries.map { it.key },
        )
        assertEquals(Head.Dome, Head.of("dome"))
        assertEquals("a head it does not know is a squircle, as in the window", Head.Squircle, Head.of("star"))
    }

    @Test
    fun every_head_has_its_points_clockwise_from_the_top_centre() {
        for (head in Head.entries) {
            val points = headDef(head).outline()
            assertEquals(HEAD_POINTS, points.size)
            val first = points[0]
            assertTrue("$head starts at the top centre: ${first.x}", abs(first.x - 16.0) < 0.8)
            assertTrue("$head starts at the top", points.all { it.y >= first.y - 3.0 })
            assertTrue("$head goes clockwise", points[1].x > first.x)
            assertTrue("$head is in its square", points.all { it.x in 0.0..32.0 && it.y in 0.0..32.0 })
        }
    }

    @Test
    fun nothing_ever_leaves_the_heads_outline() {
        // Each change of each head, through the change and a little after; the size and
        // the seed turn with the changes.
        val seeds = listOf("bounds", "ada", "row-7", "page")
        var combo = 0
        for (head in Head.entries) {
            for (from in Expression.entries) {
                for (to in Expression.entries) {
                    combo += 1
                    val life = Life(seedOf(seeds[combo % seeds.size]), from, head, teal, sizes[combo % sizes.size])
                    var t = 0.0
                    while (t < 1.0) {
                        life.draw(t, false)
                        t += 0.2
                    }
                    life.say(to, 0.0, t, false)
                    val change = t
                    while (t < change + 2.4) {
                        val wrong = outside(life.draw(t, false))
                        assertNull("$wrong: $head, $from to $to, ${t - change} s in", wrong)
                        t += if (t - change < 1.8) 0.1 else 0.3
                    }
                }
            }
        }
    }

    @Test
    fun any_head_morphs_into_any_other_within_its_outline() {
        for (from in Head.entries) {
            for (to in Head.entries) {
                val life = Life(1, Expression.Asking, from, teal, FaceSize.Tiny)
                life.setHead(to, 0.0, false)
                for (step in 0..8) {
                    val t = Timing.COVER * step / 8.0
                    val drawing = life.draw(t, false)
                    assertNull("$from to $to at $t", outside(drawing))
                    if (step == 8) {
                        val there = smooth(headDef(to).outline())
                        assertTrue(
                            "$from became $to",
                            drawing.head.zip(there).all { (a, b) -> abs(a.x - b.x) < 1e-9 && abs(a.y - b.y) < 1e-9 },
                        )
                    }
                }
            }
        }
    }

    @Test
    fun a_new_head_and_a_new_colour_ease_as_the_theme_cross_fades() {
        val red = doubleArrayOf(229.0, 83.0, 75.0)
        val life = Life(7, Expression.Asleep, Head.Dome, teal, FaceSize.Small)
        life.setHead(Head.Cloud, 10.0, false)
        life.setColour(red, 10.0, false)
        for (step in 0..10) {
            val x = step / 10.0
            val k = 1.0 - (1.0 - x) * (1.0 - x) * (1.0 - x)
            assertEquals(k, life.headProgress(10.0 + x * Timing.COVER), 1e-3)
            val rgb = life.draw(10.0 + x * Timing.COVER, false).rgb
            for (i in 0..2) assertEquals(teal[i] + (red[i] - teal[i]) * k, rgb[i], 0.5)
        }
    }

    @Test
    fun a_glint_shows_from_22_dp_and_a_second_from_40_dp() {
        fun glints(size: FaceSize) = Life(3, Expression.Busy, Head.Pill, teal, size).draw(0.0, true).glints.size
        assertEquals("none at 16 dp", 0, glints(FaceSize.Tiny))
        assertEquals("one in each eye at 22 dp", 2, glints(FaceSize.Small))
        assertEquals("two in each eye from 40 dp", 4, glints(FaceSize.Medium))
        assertEquals(4, glints(FaceSize.Large))
    }

    @Test
    fun a_change_starts_from_what_is_on_screen() {
        val life = Life(5, Expression.Waiting, Head.Dome, teal, FaceSize.Large)
        life.say(Expression.Done, 0.0, 1.0, false)
        val before = life.draw(1.3, false)
        life.say(Expression.Error, 0.0, 1.3, false)
        val after = life.draw(1.3, false)
        before.eyes[0].zip(after.eyes[0]).forEach { (a, b) ->
            assertEquals(a.x, b.x, 1e-9)
            assertEquals(a.y, b.y, 1e-9)
        }
        assertEquals(before.place(P(16.0, 16.0)).y, after.place(P(16.0, 16.0)).y, 1e-9)
    }

    @Test
    fun reduced_motion_draws_the_expression_at_rest() {
        val life = Life(9, Expression.Busy, Head.Squircle, teal, FaceSize.Small)
        life.say(Expression.Blocked, 0.0, 0.0, true)
        val jumped = life.draw(0.1, true)
        val rest = Life(9, Expression.Blocked, Head.Squircle, teal, FaceSize.Small).draw(0.0, true)
        assertEquals(rest.roll, jumped.roll, 1e-9)
        assertEquals(0.0, jumped.blink, 0.0)
    }

    @Test
    fun a_face_draws_nothing_between_two_acts_and_wakes_for_its_next() {
        val offline = Life(2, Expression.Offline, Head.Egg, teal, FaceSize.Small)
        offline.draw(5.0, false)
        assertFalse(offline.moving(5.0))
        assertNull(offline.nextEvent(5.0, false))
        for (expression in listOf(Expression.Awake, Expression.Asleep, Expression.Waiting, Expression.Blocked)) {
            val life = Life(2, expression, Head.Egg, teal, FaceSize.Row)
            var last = life.sketch(0.0, false)
            var moved = 0
            for (frame in 1..6000) {
                val t = frame / 60.0
                val before = (frame - 1) / 60.0
                val asked = life.moving(before) || life.nextEvent(before, false)!! <= t
                val now = life.sketch(t, false)
                if (asked) moved += 1 else assertEquals("$expression at $t: a move nothing asked for", last, now)
                last = now
            }
            assertTrue("$expression rests most of the time: $moved of 6000", moved in 100..3000)
        }
    }

    @Test
    fun a_reaction_plays_once_over_a_state_and_never_over_asking() {
        val life = Life(4, Expression.Busy, Head.Tv, teal, FaceSize.Small)
        life.react(Expression.Done, 10.0, false)
        life.say(Expression.Unread, 11.0, 11.0, false)
        assertEquals("held back by it", Expression.Done, life.state)
        life.settle(10.0 + Timing.DONE_PLAYS, false)
        assertEquals(Expression.Unread, life.state)
        life.react(Expression.Error, 50.0, false)
        life.say(Expression.Asking, 51.0, 51.0, false)
        assertEquals("asking cuts it short", Expression.Asking, life.state)
        life.react(Expression.Done, 90.0, false)
        assertEquals("and none starts over it", Expression.Asking, life.state)
    }
}
