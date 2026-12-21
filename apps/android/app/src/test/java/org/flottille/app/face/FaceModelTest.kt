package org.flottille.app.face

import kotlin.math.abs
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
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
        // Each change of each head, through the change and a little after; the size, still or
        // alive and the seed turn with the changes.
        val seeds = listOf("bounds", "ada", "row-7", "page")
        var combo = 0
        for (head in Head.entries) {
            for (from in Expression.entries) {
                for (to in Expression.entries) {
                    combo += 1
                    val alive = combo % 2 == 0
                    val life = Life(seedOf(seeds[combo % seeds.size]), from, head, teal, sizes[combo % sizes.size])
                    var t = 0.0
                    while (t < 1.0) {
                        life.draw(t, false, alive)
                        t += 0.2
                    }
                    life.set(to, t, alive, false)
                    val change = t
                    while (t < change + 2.4) {
                        val wrong = outside(life.draw(t, false, alive))
                        assertNull("$wrong: $head, $from to $to, ${t - change} s in, alive $alive", wrong)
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
                    val drawing = life.draw(t, false, true)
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
            val rgb = life.draw(10.0 + x * Timing.COVER, false, false).rgb
            for (i in 0..2) assertEquals(teal[i] + (red[i] - teal[i]) * k, rgb[i], 0.5)
        }
    }

    @Test
    fun a_glint_shows_from_22_dp_and_a_second_from_40_dp() {
        fun glints(size: FaceSize) = Life(3, Expression.Busy, Head.Pill, teal, size).draw(0.0, true, false).glints.size
        assertEquals("none at 16 dp", 0, glints(FaceSize.Tiny))
        assertEquals("one in each eye at 22 dp", 2, glints(FaceSize.Small))
        assertEquals("two in each eye from 40 dp", 4, glints(FaceSize.Medium))
        assertEquals(4, glints(FaceSize.Large))
    }

    @Test
    fun a_change_starts_from_what_is_on_screen() {
        val life = Life(5, Expression.Thinking, Head.Dome, teal, FaceSize.Large)
        life.set(Expression.Done, 1.0, true, false)
        val before = life.draw(1.3, false, true)
        life.set(Expression.Error, 1.3, true, false)
        val after = life.draw(1.3, false, true)
        before.eyes[0].zip(after.eyes[0]).forEach { (a, b) ->
            assertEquals(a.x, b.x, 1e-9)
            assertEquals(a.y, b.y, 1e-9)
        }
        assertEquals(before.place(P(16.0, 16.0)).y, after.place(P(16.0, 16.0)).y, 1e-9)
    }

    @Test
    fun loading_waves_the_eyes_and_shimmers_inside_the_head() {
        val life = Life(4, Expression.Loading, Head.Bean, teal, FaceSize.Small)
        val heights = (0 until 12).map { life.draw(it * 0.1, false, false).eyes[0][0].y }
        assertTrue("the eyes bob", heights.max() - heights.min() > 1.5)
        assertTrue("a shimmer crosses the head", (0 until 32).any { life.draw(it * 0.05, false, false).shimmer.isNotEmpty() })
        assertTrue("a loading moves for ever", life.endless(false))
    }

    @Test
    fun a_still_face_draws_no_frame_at_rest_and_wakes_for_its_next_event() {
        // Offline: no blink, no glance, no breath; nothing to wake for.
        val offline = Life(2, Expression.Offline, Head.Egg, teal, FaceSize.Small)
        offline.draw(5.0, false, false)
        assertFalse(offline.moving(5.0, false))
        assertNull(offline.nextEvent())

        // Asleep: a slow breath now and then, at rest between two, and always alive.
        val asleep = Life(2, Expression.Asleep, Head.Egg, teal, FaceSize.Small)
        assertTrue("an alive face breathes", asleep.moving(5.0, true))
        var breaths = 0
        var at = 0.0
        var was = false
        while (at < 40.0) {
            asleep.draw(at, false, false)
            val moving = asleep.moving(at, false)
            if (moving && !was) breaths++
            if (!moving) assertTrue("its next breath is ahead", asleep.nextEvent()!! > at)
            was = moving
            at += 0.02
        }
        assertTrue("it breathes now and then: $breaths", breaths >= 3)

        // Thinking: it blinks and glances now and then, and is at rest between.
        val thinking = Life(2, Expression.Thinking, Head.Egg, teal, FaceSize.Small)
        var t = 0.0
        var rested = false
        var blinked = false
        while (t < 30.0) {
            val drawing = thinking.draw(t, false, false)
            if (drawing.blink > 0.5) blinked = true
            if (!thinking.moving(t, false)) {
                rested = true
                assertTrue("its next event is ahead", thinking.nextEvent()!! > t)
            }
            t += 0.02
        }
        assertTrue(rested && blinked)
    }

    @Test
    fun the_idle_life_is_seeded_and_never_loops() {
        fun roll(seed: Int, t: Double) = Life(seed, Expression.Busy, Head.Egg, teal, FaceSize.Large).draw(t, false, true).roll
        assertEquals("the same seed, the same story", roll(1, 3.0), roll(1, 3.0), 0.0)
        assertNotEquals("a seed per face", roll(1, 3.0), roll(2, 3.0))
        val (a, b) = Rng(7) to Rng(7)
        assertEquals((0 until 5).map { a.next() }, (0 until 5).map { b.next() })
        assertTrue((0 until 100).all { abs(fbm(it * 0.37, 3)) <= 1.0 })
    }

    @Test
    fun reduced_motion_draws_the_expression_at_rest() {
        val life = Life(9, Expression.Busy, Head.Squircle, teal, FaceSize.Small)
        life.set(Expression.Blocked, 0.0, false, true)
        val jumped = life.draw(0.1, true, false)
        val rest = Life(9, Expression.Blocked, Head.Squircle, teal, FaceSize.Small).draw(0.0, true, false)
        assertEquals(rest.roll, jumped.roll, 1e-9)
        assertEquals(0.0, jumped.blink, 0.0)
    }

    @Test
    fun an_offline_mouth_drifts_only_where_it_is_drawn_every_frame() {
        // As the window's: an alive offline face with a mouth keeps drawing for its mouth's slow
        // drift; a still one stays at rest, its mouth with it.
        val alive = Life(4, Expression.Busy, Head.Pill, teal, FaceSize.Large)
        alive.setMouth(true, 0.0, true)
        alive.set(Expression.Offline, 0.0, true, false)
        assertTrue("an alive offline face draws its mouth's drift", alive.moving(20.0, true) && alive.endless(true))
        assertFalse("without a mouth, as before", Life(4, Expression.Offline, Head.Pill, teal, FaceSize.Large).moving(20.0, true))
        val still = Life(4, Expression.Busy, Head.Pill, teal, FaceSize.Large)
        still.setMouth(true, 0.0, true)
        still.set(Expression.Offline, 0.0, false, false)
        assertFalse("a still one is at rest", still.moving(20.0, false))
        assertEquals("and its mouth does not drift", still.draw(20.0, false, false).mouth, still.draw(24.5, false, false).mouth)
    }
}
