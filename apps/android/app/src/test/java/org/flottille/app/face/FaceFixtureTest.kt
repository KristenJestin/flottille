package org.flottille.app.face

import androidx.compose.ui.graphics.Color
import java.io.File
import org.flottille.app.shadeOf
import kotlin.math.abs
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/**
 * The phone's face is held to the fixture the window makes (`crates/flottille-window/src/face/phone.txt`,
 * `phone.rs`): every number of the model, by name, the acts each expression lives by, those a seed gives it
 * over two minutes, and the frames of scenarios through each entry beat and its acts. The window's test holds
 * the window to the same file; CI runs both when either face or the fixture changes.
 */
class FaceFixtureTest {
    /** The repository's root, from the module's folder the tests run in. */
    private val root: File = generateSequence(File(System.getProperty("user.dir")).absoluteFile) { it.parentFile }
        .first { File(it, "crates/flottille-window/src/face/phone.txt").isFile }

    private val fixture = File(root, "crates/flottille-window/src/face/phone.txt").readLines()

    private val teal = doubleArrayOf(57.0, 197.0, 187.0)

    private val eyes = listOf(
        Eye.Round to "round", Eye.Wide to "wide", Eye.Ease to "ease", Eye.Keen to "keen", Eye.Focus to "focus",
        Eye.Sad to "sad", Eye.Stuck to "stuck", Eye.Happy to "happy", Eye.Sleep to "sleep",
    )
    private val sizes = FaceSize.entries.map { it to it.name.lowercase() }

    private fun flat(points: List<P>): List<Double> = points.flatMap { listOf(it.x, it.y) }

    private fun opt(v: Double?): List<Double> = if (v == null) listOf(0.0, 0.0) else listOf(1.0, v)

    private fun flag(v: Boolean) = if (v) 1.0 else 0.0

    private fun shape(m: MouthShape) = listOf(m.w, m.curve, m.tilt, m.top, m.bottom, m.wave, m.freq, m.phase)

    private fun look(l: Look) = listOf(l.yaw, l.pitch, l.roll, l.gx, l.gy, l.bob, l.sy, l.drop, l.squint, l.left, l.right)

    /** An act as the fixture names it. */
    private fun named(act: Act) = act.name.replaceFirstChar { it.lowercase() }

    private fun expressionNamed(name: String) = Expression.entries.first { it.name.lowercase() == name }

    /** Every number of the phone's model, by the window's names. */
    private fun numbers(): Map<String, List<Double>> {
        val out = LinkedHashMap<String, List<Double>>()
        fun put(key: String, vararg values: Double) {
            out[key] = values.toList()
        }
        fun put(key: String, values: List<Double>) {
            out[key] = values
        }
        Timing.apply {
            put("CHANGE", CHANGE); put("TO_ASLEEP", TO_ASLEEP); put("TO_OFFLINE", TO_OFFLINE); put("FROM_SLEEP", FROM_SLEEP)
            put("TO_ERROR", TO_ERROR); put("POSE_C", POSE_C); put("SHAPE_S", SHAPE_S)
            put("BLINK_CLOSE", BLINK_CLOSE); put("BLINK_HOLD", BLINK_HOLD); put("BLINK_OPEN", BLINK_OPEN)
            put("BLINK_DOUBLE_GAP", BLINK_DOUBLE_GAP); put("BLINK_LAG", BLINK_LAG)
            put("BLINK_INTERVAL_BIAS", BLINK_INTERVAL_BIAS); put("SACCADE", SACCADE); put("SACCADE_S", SACCADE_S)
            put("HEAD_FOLLOW_DELAY", HEAD_FOLLOW_DELAY); put("HEAD_FOLLOW", HEAD_FOLLOW); put("FOLLOW_ACT", FOLLOW_ACT); put("GLANCE_MOVES", GLANCE_MOVES); put("HOP_ANTICIPATE", HOP_ANTICIPATE)
            put("HOP_RISE", HOP_RISE); put("HOP_FALL", HOP_FALL); put("HOP_LAND", HOP_LAND); put("HOP_SETTLE", HOP_SETTLE)
            put("HOP_HEIGHT", HOP_HEIGHT); put("SHAKE", SHAKE); put("SHAKE_HZ", SHAKE_HZ); put("SHAKE_X", SHAKE_X)
            put("SHAKE_ROLL", SHAKE_ROLL); put("SHAKE_EASE_IN", SHAKE_EASE_IN); put("ALERT", ALERT)
            put("FUME_TREMBLE_FROM", FUME_TREMBLE_FROM); put("FUME_TREMBLE_TO", FUME_TREMBLE_TO)
            put("FUME_TREMBLE_IN", FUME_TREMBLE_IN); put("FUME_TREMBLE_OUT", FUME_TREMBLE_OUT); put("FUME_YAW_HZ", FUME_YAW_HZ)
            put("FUME_ROLL_HZ", FUME_ROLL_HZ); put("FUME_YAW", FUME_YAW); put("FUME_ROLL", FUME_ROLL)
            put("FUME_POP_RISE", FUME_POP_RISE); put("FUME_POP_FALL", FUME_POP_FALL); put("FUME_POP", FUME_POP)
            put("GLANCE_ROLL", GLANCE_ROLL); put("WAKE", WAKE); put("TIRED_AFTER", TIRED_AFTER); put("TIRED_IN", TIRED_IN)
            put("DONE_PLAYS", DONE_PLAYS); put("ERROR_PLAYS", ERROR_PLAYS)
            put("GLANCE_EVERY", GLANCE_EVERY.toList())
            put("GLANCE_AREA", GLANCE_AREA.flatMap { it.toList() })
            put("COVER", COVER)
            put("VARIANT", VARIANT); put("MOUTH_GROW_FROM", MOUTH_GROW_FROM); put("MOUTH_EYES_UP", MOUTH_EYES_UP)
            put("MOUTH_BLINK_NUDGE", MOUTH_BLINK_NUDGE); put("MOUTH_BLINK_SQUASH", MOUTH_BLINK_SQUASH)
        }
        put("TOP", TOP.toDouble())
        put("EYE_POINTS", EYE_POINTS.toDouble())
        put("HEAD_POINTS", HEAD_POINTS.toDouble())
        put("HEXAGON", flat(HEXAGON))
        put("TV", flat(TV))
        put("REST", look(Look()))
        put("EYE_INK", EYE_INK.toList())
        put("VIEW", VIEW.toList())
        put("EYE_ANGLE", EYE_ANGLE); put("TURN", TURN); put("START", START)
        put("NEUTRAL", NEUTRAL.toList())
        put("FREE_LIGHTNESS", FREE_LIGHTNESS.toList())
        put("CLOSED_WEIGHT", CLOSED_WEIGHT)
        Glint.apply {
            put("AT", AT.toList()); put("RADIUS", RADIUS); put("OPACITY", OPACITY); put("FOLLOW", FOLLOW)
            put("LID_POWER", LID_POWER); put("DIM_SIZE", DIM_SIZE); put("SECOND_AT", SECOND_AT.toList())
            put("SECOND_RADIUS", SECOND_RADIUS); put("SECOND_OPACITY", SECOND_OPACITY)
            put("FIT_MARGIN", FIT_MARGIN); put("FIT_STEPS", FIT_STEPS.toDouble()); put("FIT_PUSH", FIT_PUSH)
            put("FIT_FADE_FROM", FIT_FADE_FROM); put("FIT_FADE_BAND", FIT_FADE_BAND)
        }
        put("MOUTH_BASE", shape(MOUTH_BASE))
        put("SQUINT", SQUINT.toList())
        DONE.let { d ->
            put(
                "DONE", d.squash, d.puffAt, d.puffFor, d.puffW, d.puffH, d.squint, d.squintAt, d.squintIn,
                d.nodAt, d.nodFor, d.nodPitch, d.nodBob,
            )
        }
        for (head in Head.entries) {
            val def = headDef(head)
            val values = when (val k = def.kind) {
                is HeadKind.Superellipse -> listOf(0.0, k.a, k.bTop, k.bBottom, k.nTop, k.nBottom)
                is HeadKind.Stadium -> listOf(1.0, k.a, k.r)
                is HeadKind.Rounded -> listOf(2.0, k.r) + flat(k.core)
                is HeadKind.Egg -> listOf(3.0, k.a, k.b, k.n, k.taper)
                is HeadKind.Bean -> listOf(4.0, k.a, k.b, k.n, k.dent, k.dentWidth)
                is HeadKind.Eared -> listOf(5.0, k.a, k.b, k.n, k.ear, k.earY, k.earWidth)
                is HeadKind.Cloud -> listOf(6.0, k.a, k.b, k.n, k.puff, k.puffs)
            } + listOf(def.cx, def.cy, def.eyesY, def.spread, def.base, def.mouthY)
            put("head.${head.key}", values)
            put("head.${head.key}.outline", flat(def.outline()))
        }
        for ((eye, name) in eyes) {
            val d = eye.def
            put("eye.$name", listOf(d.rx, d.ry) + opt(d.top) + listOf(d.topSlope) + opt(d.bottom))
            put("eye.$name.outline.1", flat(eye.outline(1.0)))
            put("eye.$name.outline.0.85", flat(eye.outline(0.85)))
        }
        for (expression in Expression.entries) {
            val e = expressionDef(expression)
            val blink = e.blink?.let { listOf(1.0, it.between[0], it.between[1], it.double) } ?: listOf(0.0, 0.0, 0.0, 0.0)
            val name = expression.name.lowercase()
            put(
                "expression.$name",
                listOf(eyes.indexOfFirst { it.first == e.eye }.toDouble(), e.weight) + look(e.look) + blink +
                    listOf(e.alpha, e.grey, e.glint, flag(e.calm)),
            )
            val m = mouthDef(expression)
            val motion = when (val k = m.motion) {
                MouthMotion.Still -> listOf(0.0)
                is MouthMotion.Follow -> listOf(1.0, k.follow)
                is MouthMotion.Pop -> listOf(2.0, k.from, k.duration, k.s)
                is MouthMotion.Wobble -> listOf(3.0, k.shake)
                is MouthMotion.Clench -> listOf(4.0, k.jitter, k.hz)
                MouthMotion.Settle -> listOf(5.0)
            }
            put("mouth.$name", shape(m.shape) + listOf(m.weight, m.alpha) + motion)
            put("mouth.$name.outline", flat(m.shape.outline()))
            for (to in Expression.entries) put("change.$name.${to.name.lowercase()}", changeLength(expression, to))
        }
        for ((size, name) in sizes) {
            val d = detail(size)
            put("detail.$name", d.eye, d.spread, d.weight, d.gain, d.lid, d.glint, flag(d.glint2), d.mouth, d.mouthWave)
        }
        return out
    }

    /** One frame as the window's fixture notes it (`phone.rs`, `frame`). */
    private fun frame(d: Drawing): List<Double> {
        val v = mutableListOf(d.roll, d.alpha, d.blink, d.rgb[0], d.rgb[1], d.rgb[2])
        for (at in listOf(0, 12, 24, 36)) {
            val p = d.place(d.head[at * d.head.size / 48])
            v += listOf(p.x, p.y)
        }
        for (eye in d.eyes) {
            v += listOf(eye[3].x, eye[3].y, eye[eye.size / 2].x, eye[eye.size / 2].y, eye.size.toDouble())
        }
        v += d.glints.size.toDouble()
        v += d.glints.firstOrNull()?.let { listOf(it.first[0].x, it.first[0].y, it.second) } ?: listOf(0.0, 0.0, 0.0)
        v += listOf(d.mouth.size.toDouble(), d.mouthAlpha)
        v += if (d.mouth.isEmpty()) List(4) { 0.0 } else d.mouth[0].let { a -> d.mouth[d.mouth.size / 2].let { b -> listOf(a.x, a.y, b.x, b.y) } }
        return v
    }

    private fun close(a: Double, b: Double, tolerance: Double) = abs(a - b) <= tolerance * maxOf(abs(a), 1.0)

    @Test
    fun the_phones_heads_and_palette_are_the_cores() {
        val heads = fixture.first { it.startsWith("h ") }.split(' ').drop(1)
        assertEquals("the core's heads (FACE_HEADS), in its order", heads, Head.entries.map { it.key })
        val colours = fixture.first { it.startsWith("c ") }.split(' ').drop(1)
        assertEquals("the core's colours (FACE_COLOURS)", 8, colours.size)
        for (colour in colours) {
            val (word, hex) = colour.split(':')
            assertEquals("$word, in the window's shade", Color(0xFF000000 or hex.toLong(16)), shadeOf(word))
        }
    }

    private fun rgbOf(hex: String): DoubleArray = hex.toLong(16).let { v -> doubleArrayOf(((v shr 16) and 0xff).toDouble(), ((v shr 8) and 0xff).toDouble(), (v and 0xff).toDouble()) }

    @Test
    fun a_free_colour_takes_the_windows_shade() {
        val free = fixture.first { it.startsWith("f ") }.split(' ').drop(1)
        assertTrue("the fixture's free colours", free.size >= 4)
        // A colour inside the band is its own shade.
        assertEquals("7b4fd6:123,79,214", free.first())
        assertTrue(freeShade(rgbOf("7b4fd6")).contentEquals(rgbOf("7b4fd6")))
        for (said in free) {
            val (hex, shade) = said.split(':')
            val theirs = shade.split(',').map { it.toDouble() }
            val ours = freeShade(rgbOf(hex))
            theirs.zip(ours.toList()).forEachIndexed { i, (a, b) ->
                assertTrue("#$hex, value $i: the window says $a, the phone $b", close(a, b, 1e-9))
            }
        }
    }

    @Test
    fun a_bots_face_colour_is_a_name_or_any_hex() {
        assertEquals("a name, its shade", shadeOf("teal"), faceShadeOf("teal"))
        val free = freeShade(rgbOf("12ab34"))
        val drawn = faceShadeOf("#12ab34")
        listOf(drawn.red, drawn.green, drawn.blue).zip(free.toList()).forEach { (a, b) ->
            assertTrue("$a for $b", abs(a * 255.0 - b) < 0.5)
        }
        assertEquals("not a colour: grey", shadeOf("grey"), faceShadeOf("#12ab3"))
    }

    @Test
    fun every_number_of_the_phones_model_is_the_windows() {
        val kept = fixture.filter { it.startsWith("n ") }.associate { line ->
            val words = line.split(' ')
            words[1] to words.drop(2).map { it.toDouble() }
        }
        val ours = numbers()
        assertEquals("the same numbers by name", kept.keys.sorted(), ours.keys.sorted())
        for ((key, values) in kept) {
            val mine = ours.getValue(key)
            assertEquals(key, values.size, mine.size)
            values.zip(mine).forEachIndexed { i, (theirs, phone) ->
                assertTrue("$key, value $i: the window says $theirs, the phone $phone", close(theirs, phone, 1e-9))
            }
        }
    }

    @Test
    fun every_constant_of_the_phones_model_is_in_the_fixture() {
        val source = File(root, "apps/android/app/src/main/java/org/flottille/app/face/Model.kt").readLines()
        val ours = numbers()
        val declaration = Regex("""^\s*(?:(?:internal|private)\s+)?(?:const\s+)?val\s+([A-Za-z_][A-Za-z0-9_]*)\s*[=:]""")
        var seen = 0
        for (line in source) {
            val name = declaration.find(line)?.groupValues?.get(1) ?: continue
            // Only the model's constants are named in capitals; a property of a type is not one.
            if (!line.trimStart().startsWith("const") && !name.all { it.isUpperCase() || it.isDigit() || it == '_' }) continue
            if (name.any { it.isLowerCase() }) fail("a constant this test cannot read: $line")
            assertTrue("$name of Model.kt is not in the fixture's numbers", name in ours)
            seen += 1
        }
        assertTrue("$seen", seen > 60)
    }

    @Test
    fun the_phone_draws_every_frame_the_window_drew() {
        var frames = 0
        var scenarios = 0
        val expected = fixture.filter { it.startsWith("d ") }.associateBy { it.split(' ').let { w -> "${w[1]} ${w[2]}" } }
        for (line in fixture.filter { it.startsWith("s ") }) {
            scenarios += 1
            val words = line.split(' ')
            val name = words[1]
            val fields = words.drop(2).associate { it.substringBefore('=') to it.substringAfter('=') }
            val size = sizes.first { it.second == fields["size"] }.first
            val life = Life(seedOf(fields.getValue("seed")), expressionNamed(fields.getValue("from")), Head.of(fields.getValue("head")), teal, size)
            if (fields["mouth"] == "1") life.setMouth(true, 0.0, true)
            val pre = fields.getValue("pre").toInt()
            val fine = fields.getValue("fine").toInt()
            val coarse = fields.getValue("coarse").toInt()
            for (i in 0 until pre) life.draw(i * 0.2, false)
            val change = pre * 0.2
            fields["to"]?.let { life.say(expressionNamed(it), change - (fields["age"]?.toDouble() ?: 0.0), change, false) }
            fields["react"]?.let { life.react(expressionNamed(it), change, false) }
            fields["head2"]?.let { life.setHead(Head.of(it), change, false) }
            fields["colour2"]?.let { c -> life.setColour(c.split(',').map { it.toDouble() }.toDoubleArray(), change, false) }
            fields["free2"]?.let { life.setColour(freeShade(rgbOf(it)), change, false) }
            fields["mouth2"]?.let { life.setMouth(it == "1", change, false) }
            val times = (0 until fine).map { change + it * 0.05 } + (0 until coarse).map { change + fine * 0.05 + it * 0.4 }
            times.forEachIndexed { k, t ->
                val theirs = expected["$name $k"] ?: error("$name has no frame $k in the fixture")
                val values = theirs.split(' ').drop(3).map { it.toDouble() }
                life.settle(t, false)
                val mine = frame(life.draw(t, false))
                assertEquals("$name, frame $k", values.size, mine.size)
                values.zip(mine).forEachIndexed { i, (a, b) ->
                    assertTrue("$name at ${"%.2f".format(t)} s, value $i: the window drew $a, the phone $b", close(a, b, 1e-7))
                }
                frames += 1
            }
        }
        assertEquals("every frame of the fixture is drawn", fixture.count { it.startsWith("d ") }, frames)
        assertTrue("$scenarios scenarios", scenarios >= 10)
    }

    @Test
    fun the_acts_an_expression_lives_by_are_the_windows() {
        val ours = Expression.entries.mapNotNull { expression ->
            expressionDef(expression).life?.let { life ->
                val times = listOf(life.every[0], life.every[1], life.first).joinToString(" ") { number(it) }
                val acts = life.acts.joinToString("") { " ${named(it.act)}:${number(it.weight)}" }
                "a ${expression.name.lowercase()} $times ${life.start?.let(::named) ?: "none"}$acts"
            }
        }
        assertEquals(fixture.filter { it.startsWith("a ") }, ours)
    }

    /** A number as the window writes it: the shortest that reads back the same, a whole one with no point. */
    private fun number(v: Double): String = if (v == Math.rint(v)) v.toLong().toString() else v.toString()

    @Test
    fun the_same_seed_gives_the_same_acts_in_the_window_and_on_the_phone() {
        val lives = fixture.filter { it.startsWith("l ") }
        assertTrue("${lives.size} lives", lives.size >= 20)
        for (line in lives) {
            val words = line.split(' ')
            val life = Life(seedOf(words[2]), expressionNamed(words[1]), Head.Egg, teal, FaceSize.Row)
            val ours = mutableListOf<String>()
            var last: Playing? = null
            for (frame in 0 until (if (words[1] == "unread") 660 else 120) * 20) {
                life.sketch(frame / 20.0, false)
                val act = life.playing ?: continue
                if (act === last) continue
                last = act
                ours += "${number(act.t0)}:${named(act.act)}" + if (act.act.ways == 0) "" else ".${act.way + 1}"
            }
            assertEquals("${words[1]}, seed ${words[2]}", words.drop(3), ours)
        }
    }
}
