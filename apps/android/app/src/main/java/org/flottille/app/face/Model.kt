package org.flottille.app.face

import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.hypot
import kotlin.math.pow
import kotlin.math.sin

/*
 * The face's numbers, the window's (`crates/flottille-window/src/face/model.rs`), which are the
 * prototype's (`docs/research/face.html`, "The model"): the outlines of the eyes and of the heads,
 * the expressions, the timing, the glint, the mouth (an option) and the tuning of each size. Everything is in a square of
 * 32 units, y down. Both faces are held to one fixture the window makes,
 * `crates/flottille-window/src/face/phone.txt`: every number of the model and the drawings of
 * scenarios through each expression (the window's `face/phone.rs`, the phone's `FaceFixtureTest`).
 */

/** A point of an outline, in units of the 32-unit square. */
data class P(val x: Double, val y: Double)

// ── Easing ──────────────────────────────────────────────────────────────────────────────────────

internal fun clamp01(v: Double): Double = v.coerceIn(0.0, 1.0)

internal fun lerp(a: Double, b: Double, k: Double): Double = a + (b - a) * k

internal fun smoothstep(k: Double): Double {
    val q = clamp01(k)
    return q * q * (3.0 - 2.0 * q)
}

internal fun inCubic(k: Double): Double = clamp01(k).pow(3)

internal fun outCubic(k: Double): Double = 1.0 - (1.0 - clamp01(k)).pow(3)

/** Overshoot only: arrives past the target and settles back. */
internal fun outBack(k: Double, s: Double): Double {
    val q = clamp01(k) - 1.0
    return 1.0 + (s + 1.0) * q * q * q + s * q * q
}

/** Anticipation and overshoot: pulls back a little, goes, passes the target, settles. */
internal fun inOutBack(k: Double, c: Double): Double {
    val q = clamp01(k)
    val c2 = c * 1.525
    return if (q < 0.5) {
        (2.0 * q).pow(2) * ((c2 + 1.0) * 2.0 * q - c2) / 2.0
    } else {
        ((2.0 * q - 2.0).pow(2) * ((c2 + 1.0) * (2.0 * q - 2.0) + c2) + 2.0) / 2.0
    }
}

/** sin²(πq) on 0 < q < 1, else 0. */
internal fun bump(q: Double): Double = if (q <= 0.0 || q >= 1.0) 0.0 else sin(PI * q).pow(2)

// ── Chance ────────────────────────────────────────────────────────────────────────────

/** An unsigned 32-bit number held in an Int, as a Double. */
private fun unsigned(v: Int): Double = (v.toLong() and 0xffffffffL).toDouble()

/** A seeded generator: the same seed, the same story (xorshift, as the window's). */
internal class Rng(seed: Int) {
    private var s: Int = ((seed xor 0x5bd1e995) * 0x27d4eb2d) xor (seed ushr 13)

    init {
        if (s == 0) s = 1
    }

    /** A number in [0, 1). */
    fun next(): Double {
        var v = s
        v = v xor (v shl 13)
        v = v xor (v ushr 17)
        v = v xor (v shl 5)
        s = v
        return unsigned(v) / 4_294_967_296.0
    }

    /** A number between the two bounds. */
    fun within(bounds: DoubleArray): Double = within(bounds[0], bounds[1])

    fun within(a: Double, b: Double): Double = a + next() * (b - a)
}

/** A seed for a face from its name: the same face, the same life (FNV-1a, as the window's). */
fun seedOf(name: String): Int = name.toByteArray(Charsets.UTF_8).fold(0x811c9dc5.toInt()) { h, b ->
    (h xor (b.toInt() and 0xff)) * 0x01000193
}

// ── Timing (seconds) ────────────────────────────────────────────────────────────────────────────

internal object Timing {
    /** How long a change takes, by where it goes. */
    const val CHANGE = 0.5
    const val TO_ASLEEP = 1.6
    const val TO_OFFLINE = 1.3
    const val FROM_SLEEP = 0.9
    const val TO_ERROR = 0.42

    /** The head and the gaze move on inOutBack(c); the eye outlines on outBack(s). */
    const val POSE_C = 1.0
    const val SHAPE_S = 1.3

    const val BLINK_CLOSE = 0.07
    const val BLINK_HOLD = 0.03
    const val BLINK_OPEN = 0.16
    const val BLINK_DOUBLE_GAP = 0.12
    const val BLINK_INTERVAL_BIAS = 1.5

    /** One eye blinks up to this late after the other. */
    const val BLINK_LAG = 0.035

    const val SACCADE = 0.09
    const val SACCADE_S = 1.0
    const val HEAD_FOLLOW_DELAY = 0.08
    const val HEAD_FOLLOW = 0.7

    /** How long the head follows the eyes in an act, and what is added to it for how long one moves. */
    const val FOLLOW_ACT = 0.42
    const val GLANCE_MOVES = 0.17

    const val HOP_ANTICIPATE = 0.12
    const val HOP_RISE = 0.22
    const val HOP_FALL = 0.2
    const val HOP_LAND = 0.12
    const val HOP_SETTLE = 0.29
    const val HOP_HEIGHT = 3.2

    const val SHAKE = 0.65
    const val SHAKE_HZ = 3.2
    const val SHAKE_X = 1.6
    const val SHAKE_ROLL = 5.0
    const val SHAKE_EASE_IN = 0.08

    const val ALERT = 0.6

    const val FUME_TREMBLE_FROM = 0.33
    const val FUME_TREMBLE_TO = 0.72
    const val FUME_TREMBLE_IN = 0.12
    const val FUME_TREMBLE_OUT = 0.08
    const val FUME_YAW_HZ = 14.0
    const val FUME_ROLL_HZ = 10.0
    const val FUME_YAW = 0.05
    const val FUME_ROLL = 1.6
    const val FUME_POP_RISE = 0.07
    const val FUME_POP_FALL = 0.17
    const val FUME_POP = 0.06

    /** Asking's glance: every 3 to 8 s, the eyes to a point of this area, the head following and tilting a little towards it. */
    val GLANCE_EVERY = doubleArrayOf(3.0, 8.0)
    val GLANCE_AREA = arrayOf(doubleArrayOf(-0.45, 0.45), doubleArrayOf(-0.3, 0.25))
    const val GLANCE_ROLL = 5.0

    const val WAKE = 0.6

    /** How long a message is unread before its face is tired, and how long it takes to sink. */
    const val TIRED_AFTER = 600.0
    const val TIRED_IN = 1.4

    /** How long a reaction plays over the state. */
    const val DONE_PLAYS = 3.4
    const val ERROR_PLAYS = 3.8

    /** How long the theme's cross-fade takes (the kit's `COVER`): a new head or colour eases in over it. */
    const val COVER = 0.42

    /**
     * The mouth turned on or off: it grows from this share of its size and fades in, over `VARIANT`
     * on smoothstep, while the eyes rise by `MOUTH_EYES_UP`. A blink pushes it down and squashes it a little.
     */
    const val VARIANT = 0.4
    const val MOUTH_GROW_FROM = 0.4
    const val MOUTH_EYES_UP = 1.0
    const val MOUTH_BLINK_NUDGE = 0.15
    const val MOUTH_BLINK_SQUASH = 0.1
}

// ── Eyes ────────────────────────────────────────────────────────────────────────────────────────

/** Points on the top edge of an eye's outline, left to right; the bottom edge has `TOP - 1`. */
internal const val TOP = 12

/** The points of an eye's outline. */
internal const val EYE_POINTS = 2 * TOP

/**
 * The one round eye, and the lids that cut into it. Shapes are drawn as the right eye (x > 0 is
 * outward): `topSlope > 0` drops the outer corner (sad), `< 0` the inner one (stuck).
 */
internal data class EyeDef(val rx: Double, val ry: Double, val top: Double?, val topSlope: Double, val bottom: Double?)

private fun lidded(top: Double?, topSlope: Double, bottom: Double?) = EyeDef(3.5, 3.6, top, topSlope, bottom)

internal enum class Eye(val def: EyeDef) {
    Round(lidded(null, 0.0, null)),
    Wide(EyeDef(4.1, 4.4, null, 0.0, null)),

    /** Lids at ease. */
    Ease(lidded(-1.85, 0.0, null)),

    /** A little larger than round. */
    Keen(EyeDef(3.85, 4.1, null, 0.0, null)),
    Focus(lidded(-1.4, 0.0, null)),
    Sad(lidded(-1.0, 0.42, null)),

    /** A frown, softer than anger. */
    Stuck(lidded(-1.1, -0.3, null)),
    Happy(lidded(null, 0.0, 0.5)),
    Sleep(lidded(0.7, 0.0, 1.5)),
    ;

    /** The outline at a size: every lid cut moved towards the centre by `lid` (< 1: deeper). */
    fun outline(lid: Double): List<P> = List(EYE_POINTS) { i ->
        val d = def
        var x: Double
        var y: Double
        if (i <= TOP) {
            val s = PI * i / TOP
            x = -d.rx * cos(s)
            y = -d.ry * sin(s)
        } else {
            val s = PI * (i - TOP) / TOP
            x = d.rx * cos(s)
            y = d.ry * sin(s)
        }
        d.top?.let { y = maxOf(y, it * lid + d.topSlope * x) }
        d.bottom?.let { y = minOf(y, it * lid) }
        P(x, y)
    }
}

// ── Heads ───────────────────────────────────────────────────────────────────────────────────────

/** The points of a head's outline, clockwise from the top centre. */
internal const val HEAD_POINTS = 48

/** The shape of a head, by the name a bot's look keeps (`flottille_core::bot::FACE_HEADS`), in its order. */
enum class Head(val key: String) {
    Squircle("squircle"),
    Dome("dome"),
    Pill("pill"),
    Circle("circle"),
    Hexagon("hexagon"),
    Tv("tv"),
    Bean("bean"),
    Egg("egg"),
    Eared("eared"),
    Cloud("cloud"),
    ;

    companion object {
        /** The head named [key], a squircle for a name it does not know, as the window's. */
        fun of(key: String): Head = entries.firstOrNull { it.key == key } ?: Squircle
    }
}

internal sealed interface HeadKind {
    data class Superellipse(val a: Double, val bTop: Double, val bBottom: Double, val nTop: Double, val nBottom: Double) : HeadKind
    data class Stadium(val a: Double, val r: Double) : HeadKind
    data class Rounded(val core: List<P>, val r: Double) : HeadKind
    data class Egg(val a: Double, val b: Double, val n: Double, val taper: Double) : HeadKind
    data class Bean(val a: Double, val b: Double, val n: Double, val dent: Double, val dentWidth: Double) : HeadKind
    data class Eared(val a: Double, val b: Double, val n: Double, val ear: Double, val earY: Double, val earWidth: Double) : HeadKind
    data class Cloud(val a: Double, val b: Double, val n: Double, val puff: Double, val puffs: Double) : HeadKind
}

/**
 * A head: its outline about (cx, cy), where its eyes sit (`eyesY`, `spread` from the middle), where
 * its mouth sits (`mouthY`) and the base it squashes and tilts about.
 */
internal data class HeadDef(
    val kind: HeadKind,
    val cx: Double,
    val cy: Double,
    val eyesY: Double,
    val spread: Double,
    val base: Double,
    val mouthY: Double,
)

internal val HEXAGON = listOf(P(-6.2, -9.2), P(6.2, -9.2), P(11.0, 0.0), P(6.2, 9.2), P(-6.2, 9.2), P(-11.0, 0.0))
internal val TV = listOf(P(-9.2, -8.4), P(9.2, -8.4), P(10.4, 7.8), P(-10.4, 7.8))

internal fun headDef(head: Head): HeadDef =
    when (head) {
        Head.Squircle -> HeadDef(HeadKind.Superellipse(a = 13.0, bTop = 12.3, bBottom = 12.3, nTop = 4.0, nBottom = 4.0), 16.0, 16.5, 15.6, 6.1, 28.8, 21.6)
        Head.Dome -> HeadDef(HeadKind.Superellipse(a = 14.6, bTop = 11.6, bBottom = 7.6, nTop = 2.3, nBottom = 4.5), 16.0, 18.6, 17.4, 6.3, 26.2, 22.4)
        Head.Pill -> HeadDef(HeadKind.Stadium(a = 14.6, r = 10.0), 16.0, 16.5, 16.2, 6.5, 26.5, 21.4)
        Head.Circle -> HeadDef(HeadKind.Superellipse(a = 13.4, bTop = 13.4, bBottom = 13.4, nTop = 2.0, nBottom = 2.0), 16.0, 16.4, 15.4, 5.8, 29.8, 21.6)
        Head.Hexagon -> HeadDef(HeadKind.Rounded(HEXAGON, r = 3.6), 16.0, 16.5, 16.0, 6.1, 29.3, 21.4)
        Head.Tv -> HeadDef(HeadKind.Rounded(TV, r = 3.8), 16.0, 16.6, 16.1, 6.2, 28.2, 21.4)
        Head.Bean -> HeadDef(HeadKind.Bean(a = 14.2, b = 11.4, n = 2.6, dent = 2.2, dentWidth = 0.34), 16.0, 17.2, 17.2, 6.2, 28.6, 22.2)
        Head.Egg -> HeadDef(HeadKind.Egg(a = 13.0, b = 13.8, n = 2.2, taper = 0.12), 16.0, 16.4, 17.4, 5.5, 30.2, 23.1)
        Head.Eared -> HeadDef(HeadKind.Eared(a = 11.8, b = 11.8, n = 3.2, ear = 2.6, earY = -0.4, earWidth = 2.4), 16.0, 16.6, 16.4, 5.4, 28.4, 22.4)
        Head.Cloud -> HeadDef(HeadKind.Cloud(a = 13.0, b = 12.2, n = 3.6, puff = 0.028, puffs = 12.0), 16.0, 16.5, 16.0, 5.8, 28.9, 21.6)
    }

/** JavaScript's `Math.sign`: 0 stays 0. */
private fun sign(v: Double): Double = if (v > 0.0) 1.0 else if (v < 0.0) -1.0 else 0.0

private fun spow(v: Double, e: Double): Double = sign(v) * abs(v).pow(e)

/** The outline: 48 points clockwise from the top centre, so that any head morphs point by point into any other. */
internal fun HeadDef.outline(): List<P> {
    val dense: List<P> = when (val k = kind) {
        is HeadKind.Superellipse -> return List(HEAD_POINTS) { i ->
            val th = -PI / 2.0 + 2.0 * PI * i / HEAD_POINTS
            val s = sin(th)
            val c = cos(th)
            val (n, b) = if (s < 0.0) k.nTop to k.bTop else k.nBottom to k.bBottom
            P(cx + k.a * spow(c, 2.0 / n), cy + b * spow(s, 2.0 / n))
        }
        is HeadKind.Stadium -> return stadium(k.a, k.r, cx, cy)
        is HeadKind.Rounded -> roundedCore(k.core, k.r, cx, cy)
        is HeadKind.Egg -> curve(cx, cy) { c, s, _ -> P(k.a * spow(c, 2.0 / k.n) * (1.0 + k.taper * s), k.b * spow(s, 2.0 / k.n)) }
        is HeadKind.Bean -> curve(cx, cy) { c, s, _ ->
            val x = k.a * spow(c, 2.0 / k.n)
            val y = k.b * spow(s, 2.0 / k.n)
            val dip = if (s < 0.0) k.dent * exp(-(x / (k.dentWidth * k.a)).pow(2)) * -s else 0.0
            P(x, y + dip)
        }
        is HeadKind.Eared -> curve(cx, cy) { c, s, _ ->
            val x = k.a * spow(c, 2.0 / k.n)
            val y = k.b * spow(s, 2.0 / k.n)
            val bump = sign(c) * k.ear * exp(-((y - k.earY) / k.earWidth).pow(2)) * abs(c).pow(10)
            P(x + bump, y)
        }
        is HeadKind.Cloud -> curve(cx, cy) { c, s, t ->
            val m = 1.0 + k.puff * cos(k.puffs * (t + PI / 2.0))
            P(k.a * spow(c, 2.0 / k.n) * m, k.b * spow(s, 2.0 / k.n) * m)
        }
    }
    return resample(dense, cx)
}

private fun stadium(a: Double, r: Double, cx: Double, cy: Double): List<P> {
    val l = a - r
    val perimeter = 4.0 * l + 2.0 * PI * r
    val ends = doubleArrayOf(l, l + PI * r, 3.0 * l + PI * r, 3.0 * l + 2.0 * PI * r)
    return List(HEAD_POINTS) { i ->
        // Along the perimeter: the top's right half, the right end, the bottom, the left end, the top's left half.
        val s = i * perimeter / HEAD_POINTS
        val (x, y) = when {
            s < ends[0] -> s to -r
            s < ends[1] -> {
                val t = -PI / 2.0 + (s - ends[0]) / r
                (l + r * cos(t)) to r * sin(t)
            }
            s < ends[2] -> (l - (s - ends[1])) to r
            s < ends[3] -> {
                val t = PI / 2.0 + (s - ends[2]) / r
                (-l + r * cos(t)) to r * sin(t)
            }
            else -> (-l + (s - ends[3])) to -r
        }
        P(cx + x, cy + y)
    }
}

/** A dense closed outline resampled to 48 points spread evenly by length, clockwise from the top centre. */
private fun resample(dense: List<P>, cx: Double): List<P> {
    val top = dense.minOf { it.y }
    var start = 0
    var best = Double.POSITIVE_INFINITY
    dense.forEachIndexed { i, p ->
        val score = abs(p.x - cx) * 4.0 + p.y
        if (p.y < top + 3.0 && score < best) {
            best = score
            start = i
        }
    }
    val ring = (dense.subList(start, dense.size) + dense.subList(0, start)).toMutableList()
    if (ring[1].x < ring[0].x) {
        val tail = ring.subList(1, ring.size).reversed()
        for (j in tail.indices) ring[j + 1] = tail[j]
    }
    val n = ring.size
    val seg = DoubleArray(n) { i ->
        val a = ring[i]
        val b = ring[(i + 1) % n]
        hypot(b.x - a.x, b.y - a.y)
    }
    val total = seg.sum()
    var i = 0
    var acc = 0.0
    return List(HEAD_POINTS) { k ->
        val want = k * total / HEAD_POINTS
        while (i < n - 1 && acc + seg[i] < want) {
            acc += seg[i]
            i += 1
        }
        val f = if (seg[i] > 0.0) (want - acc) / seg[i] else 0.0
        val a = ring[i]
        val b = ring[(i + 1) % n]
        P(lerp(a.x, b.x, f), lerp(a.y, b.y, f))
    }
}

/** A convex core polygon (clockwise on screen, about the centre) grown by a disc of radius `r`, sampled densely. */
private fun roundedCore(core: List<P>, r: Double, cx: Double, cy: Double): List<P> {
    val n = core.size
    fun normal(a: P, b: P): P {
        val dx = b.x - a.x
        val dy = b.y - a.y
        val l = hypot(dx, dy)
        return P(dy / l, -dx / l)
    }
    val dense = ArrayList<P>()
    for (i in 0 until n) {
        val prev = core[(i + n - 1) % n]
        val c = core[i]
        val next = core[(i + 1) % n]
        val n0 = normal(prev, c)
        val n1 = normal(c, next)
        val a0 = kotlin.math.atan2(n0.y, n0.x)
        var a1 = kotlin.math.atan2(n1.y, n1.x)
        while (a1 < a0) a1 += 2.0 * PI
        for (j in 0..16) {
            val a = lerp(a0, a1, j / 16.0)
            dense.add(P(cx + c.x + r * cos(a), cy + c.y + r * sin(a)))
        }
        val e0 = P(c.x + r * n1.x, c.y + r * n1.y)
        val e1 = P(next.x + r * n1.x, next.y + r * n1.y)
        for (j in 1 until 24) {
            val k = j / 24.0
            dense.add(P(cx + lerp(e0.x, e1.x, k), cy + lerp(e0.y, e1.y, k)))
        }
    }
    return dense
}

/** A soft closed curve from a function of (cos t, sin t, t), t from the top, about the centre. */
private fun curve(cx: Double, cy: Double, f: (Double, Double, Double) -> P): List<P> = List(720) { i ->
    val t = -PI / 2.0 + 2.0 * PI * i / 720.0
    val p = f(cos(t), sin(t), t)
    P(cx + p.x, cy + p.y)
}

// ── Expressions ─────────────────────────────────────────────────────────────────────────────────

/** What a face says, by the name its machine says it with, in lower case (`flottille_core::bot::FACE_EXPRESSIONS`), in its order. */
enum class Expression(val label: String) {
    /** At rest: lids at ease, the corners of its mouth just lifted. */
    Awake("Awake"),

    /** At rest for a while: the eyes closed, breathing now and then. */
    Asleep("Asleep"),

    /** In its turn: it talks to itself. */
    Busy("Busy"),

    /** What it launched works: it watches something go by. */
    Waiting("Waiting for its sessions"),

    /** A message of it was not seen: it cannot keep still, then it is tired. */
    Unread("Has a message for you"),

    /** Something waits for the user: wide eyes, the head tilted. */
    Asking("Asking a question"),

    /** Something broke: sad eyes, after a shake. */
    Error("Error"),

    /** Its usage limit is reached: a frown, a huff now and then. */
    Blocked("Blocked"),

    /** Getting ready: the eyes at two heights, hopping one after the other. */
    Loading("Loading"),

    /** Asleep, grey and dim, quite still. */
    Offline("Offline"),

    /** Something went well: happy eyes, after a hop. A reaction, never a state. */
    Done("Done"),
    ;

    companion object {
        /**
         * The expression its machine says by [name]; a machine of before 0.7.4 says `thinking` of a turn that
         * thinks, and a turn is busy. Loading for a name the phone does not know.
         */
        fun of(name: String): Expression =
            if (name == "thinking") Busy else entries.firstOrNull { it.name.lowercase() == name } ?: Loading
    }
}

/**
 * Where the head and the eyes rest: yaw, pitch in [-1, 1]; roll in degrees; gx, gy the gaze in
 * [-1, 1]; bob in units; sy the head's height; drop the eyes pressed down; squint the lower lids
 * raised; left and right each eye moved up or down.
 */
internal data class Look(
    val yaw: Double = 0.0,
    val pitch: Double = 0.0,
    val roll: Double = 0.0,
    val gx: Double = 0.0,
    val gy: Double = 0.0,
    val bob: Double = 0.0,
    val sy: Double = 1.0,
    val drop: Double = 0.0,
    val squint: Double = 0.0,
    val left: Double = 0.0,
    val right: Double = 0.0,
)

/** The bounds of the time between two blinks, and the chance of a double blink. */
internal class Blinks(val between: DoubleArray, val double: Double)

/** What an expression does over time: one act among [acts], by weight, [every] so many seconds, the first [first] seconds after its change ended; [start] opens it. */
internal class ActDef(val every: DoubleArray, val first: Double, val start: Act?, val acts: List<Weighed>)

private fun lives(least: Double, most: Double, first: Double, vararg acts: Pair<Act, Double>, start: Act? = null) =
    ActDef(doubleArrayOf(least, most), first, start, acts.map { (act, weight) -> Weighed(act, weight) })

internal class ExpressionDef(
    val eye: Eye = Eye.Round,
    val weight: Double = 0.6,
    val look: Look = Look(),
    /** Asking has none (it glances), nor has offline (it is still). */
    val life: ActDef? = null,
    val blink: Blinks? = null,
    val alpha: Double = 1.0,
    val grey: Double = 0.0,
    val glint: Double = 1.0,
    /** Falling asleep or going offline: everything on smoothstep, no anticipation nor overshoot. */
    val calm: Boolean = false,
)

private fun defOf(expression: Expression): ExpressionDef =
    when (expression) {
        Expression.Awake -> ExpressionDef(
            look = Look(pitch = -0.08, roll = 2.5, squint = 0.3),
            life = lives(3.2, 7.5, 1.2, Act.Aside to 4.0, Act.Hum to 2.4, Act.SlowBlink to 2.0, Act.Breath to 2.0, Act.LookUp to 1.5, Act.Yawn to 0.6, Act.Sneeze to 0.4),
            blink = Blinks(doubleArrayOf(2.8, 6.5), 0.2), glint = 1.1,
        )
        Expression.Asleep -> ExpressionDef(
            eye = Eye.Sleep, weight = 1.2, look = Look(pitch = 0.25, bob = 0.8, roll = 4.0, sy = 0.97),
            life = lives(6.0, 12.0, 0.8, Act.SleepBreath to 5.0, Act.DeepBreath to 3.0, Act.Shift to 1.6, Act.Snort to 0.7),
            glint = 0.35, calm = true,
        )
        Expression.Busy -> ExpressionDef(
            eye = Eye.Focus, look = Look(pitch = 0.18, gy = 0.5),
            life = lives(0.05, 0.35, 0.0, Act.Phrase to 4.0, Act.Rush to 2.4, Act.Grumble to 2.2, Act.List to 1.6, Act.Exclaim to 1.8, Act.Hm2 to 1.7, Act.Nono to 1.2, Act.Aha to 0.8, Act.Sneeze to 0.35),
            blink = Blinks(doubleArrayOf(1.8, 4.8), 0.2),
        )
        Expression.Waiting -> ExpressionDef(
            eye = Eye.Ease, look = Look(yaw = -0.34, gx = -0.66, gy = 0.12, roll = -1.5),
            life = lives(3.0, 6.2, 0.5, Act.GoesBy to 5.0, Act.Zips to 2.0, Act.PassesOver to 2.4, Act.FollowsNod to 1.8, Act.GlanceBack to 1.8, Act.Yawn to 0.7),
            blink = Blinks(doubleArrayOf(2.6, 6.0), 0.15),
        )
        Expression.Unread -> ExpressionDef(
            eye = Eye.Keen, look = Look(roll = 1.0, sy = 1.01),
            life = lives(0.0, 0.3, 0.3),
            blink = Blinks(doubleArrayOf(1.6, 4.0), 0.4), glint = 1.3,
        )
        Expression.Asking -> ExpressionDef(
            eye = Eye.Wide, look = Look(pitch = -0.15, roll = -8.0, bob = -0.4),
            blink = Blinks(doubleArrayOf(2.2, 5.2), 0.3), glint = 1.25,
        )
        Expression.Offline -> ExpressionDef(
            eye = Eye.Sleep, weight = 1.2, look = Look(pitch = 0.3, bob = 1.0, sy = 0.96),
            alpha = 0.5, grey = 0.85, glint = 0.2, calm = true,
        )
        Expression.Loading -> ExpressionDef(
            look = Look(left = 0.45, right = -0.75),
            life = lives(0.7, 1.3, 0.1, Act.Wave to 3.0, Act.WaveBack to 3.0, Act.Juggle to 2.0, Act.Swap to 2.4, Act.Yawn to 1.0),
        )
        Expression.Done -> ExpressionDef(
            eye = Eye.Happy, look = Look(pitch = -0.1, squint = 0.25),
            life = lives(6.0, 12.0, 0.42, Act.Nod to 3.0, Act.SlowBlink to 2.0, Act.Hum to 2.0, start = Act.Joy),
            glint = 1.25,
        )
        Expression.Error -> ExpressionDef(
            eye = Eye.Sad, look = Look(pitch = 0.2, bob = 0.5, drop = 0.5),
            life = lives(4.0, 8.0, -0.25, Act.Tremble to 2.0, Act.Sigh to 3.0, Act.LookDown to 2.4, start = Act.Ohno),
            blink = Blinks(doubleArrayOf(3.5, 7.0), 0.1),
        )
        Expression.Blocked -> ExpressionDef(
            eye = Eye.Stuck, look = Look(pitch = 0.2, bob = 0.4, drop = 0.7),
            life = lives(4.0, 8.0, 2.5, Act.Huff to 3.0, Act.Sulk to 2.4, Act.Sigh to 1.5, Act.TapTap to 0.6),
            blink = Blinks(doubleArrayOf(4.0, 8.0), 0.05), glint = 0.9,
        )
    }

// Made at the first use: the eyes' own table is made with this file's.
private val expressionDefs by lazy { Expression.entries.map(::defOf) }

internal fun expressionDef(expression: Expression): ExpressionDef = expressionDefs[expression.ordinal]

/** How long a change takes, by where it goes. */
internal fun changeLength(from: Expression, to: Expression): Double =
    when {
        to == Expression.Asleep -> Timing.TO_ASLEEP
        to == Expression.Offline -> Timing.TO_OFFLINE
        from == Expression.Asleep || from == Expression.Offline -> Timing.FROM_SLEEP
        to == Expression.Error -> Timing.TO_ERROR
        else -> Timing.CHANGE
    }

// ── Sizes, ink, glints ──────────────────────────────────────────────────────────────────────────

/** The sizes of a face, each with its own tuning: its side in dp. */
enum class FaceSize(val side: Int) {
    /** 14 dp, tuned as 16: an avatar beside a line of text. */
    Mini(14),

    /** 16 dp: no glint. */
    Tiny(16),

    /** 22 dp, the main size: a row of a list. */
    Small(22),

    /** 36 dp, the window's row: tuned between 22 and 40, with one glint. */
    Row(36),

    /** 40 dp: a second glint. */
    Medium(40),

    /** 128 dp: a page's header. */
    Large(128),
    ;

    companion object {
        /** The face's size for an avatar of [dp]: the slot's own (14, 16, 22, 36, 40), else the next one up, as the window's. */
        fun of(dp: Float): FaceSize =
            when {
                dp <= 14f -> Mini
                dp <= 16f -> Tiny
                dp <= 22f -> Small
                dp <= 36f -> Row
                dp <= 40f -> Medium
                else -> Large
            }
    }
}

/**
 * The tuning of one size, 22 dp first: eyes × `eye`, spread × `spread`, strokes × `weight`, yaw,
 * pitch and roll × `gain`, lid cuts × `lid`, glints × `glint` (none at 16 dp), the second glint only with `glint2`,
 * the mouth × `mouth` and its waves × `mouthWave` (a short line at 16 dp).
 */
internal data class Detail(
    val eye: Double,
    val spread: Double,
    val weight: Double,
    val gain: Double,
    val lid: Double,
    val glint: Double,
    val glint2: Boolean,
    val mouth: Double,
    val mouthWave: Double,
)

internal fun detail(size: FaceSize): Detail =
    when (size) {
        // 14 dp is tuned as 16: no glint, the eyes and the stroke as large.
        FaceSize.Mini, FaceSize.Tiny -> Detail(eye = 1.19, spread = 1.0, weight = 1.5, gain = 1.2, lid = 0.8, glint = 0.0, glint2 = false, mouth = 1.25, mouthWave = 0.35)
        FaceSize.Small -> Detail(eye = 1.2, spread = 1.04, weight = 1.32, gain = 1.12, lid = 0.85, glint = 1.3, glint2 = false, mouth = 1.35, mouthWave = 0.8)
        FaceSize.Row -> Detail(eye = 1.083, spread = 1.009, weight = 1.133, gain = 1.058, lid = 0.928, glint = 1.067, glint2 = false, mouth = 1.311, mouthWave = 0.956)
        FaceSize.Medium -> Detail(eye = 1.05, spread = 1.0, weight = 1.08, gain = 1.04, lid = 0.95, glint = 1.0, glint2 = true, mouth = 1.3, mouthWave = 1.0)
        FaceSize.Large -> Detail(eye = 1.0, spread = 1.0, weight = 1.0, gain = 1.0, lid = 1.0, glint = 1.0, glint2 = true, mouth = 1.25, mouthWave = 1.0)
    }

/** The eyes' near-black, in 0–255 sRGB. */
internal val EYE_INK = doubleArrayOf(17.0, 19.0, 24.0)

/**
 * The part of the plane a face's element shows, in units: its left, its top and its side. The
 * head's moves carry it beyond its 32-unit square (a hop, a sway); the element shows them all.
 */
internal val VIEW = doubleArrayOf(-2.85, -4.5, 37.7)

/** How far round the head each eye sits, in radians, and how much the face turns by a unit of yaw. */
internal const val EYE_ANGLE = 0.55
internal const val TURN = 0.5

/** How long done's start moves, its nod the last. */
internal const val START = 1.75

/** The grey a head goes towards (offline), in 0–255 sRGB. */
internal val NEUTRAL = doubleArrayOf(138.0, 143.0, 152.0)

/**
 * The band a free colour's lightness (HSL's, 0 to 1) is held in, the palette's own: under it the
 * dark eyes would sink into the head, over it the white glints would. The window's `FREE_LIGHTNESS`.
 */
internal val FREE_LIGHTNESS = doubleArrayOf(0.45, 0.72)

/**
 * The shade a face takes for a free colour [rgb] (`#rrggbb`, 0–255 sRGB), in every theme: its hue and
 * saturation kept, its lightness held in [FREE_LIGHTNESS]. The window's `free_shade`.
 */
internal fun freeShade(rgb: DoubleArray): DoubleArray {
    val hi = maxOf(rgb[0], rgb[1], rgb[2]) / 255.0
    val lo = minOf(rgb[0], rgb[1], rgb[2]) / 255.0
    val l = (hi + lo) / 2.0
    val to = l.coerceIn(FREE_LIGHTNESS[0], FREE_LIGHTNESS[1])
    if (to == l) return rgb.copyOf()
    val span = 1.0 - abs(2.0 * l - 1.0)
    val k = if (span > 0.0) (1.0 - abs(2.0 * to - 1.0)) / span else 0.0
    return DoubleArray(3) { (to + (rgb[it] / 255.0 - l) * k) * 255.0 }
}

/** The stroke of a closed eye. */
internal const val CLOSED_WEIGHT = 1.7

/** The glints, in eye radii from the round eye's centre: the light is up and to the right. */
internal object Glint {
    val AT = doubleArrayOf(0.34, -0.4)
    const val RADIUS = 0.22
    const val OPACITY = 0.88
    const val FOLLOW = 0.18
    const val LID_POWER = 0.7
    const val DIM_SIZE = 0.75
    val SECOND_AT = doubleArrayOf(-0.3, 0.42)
    const val SECOND_RADIUS = 0.42
    const val SECOND_OPACITY = 0.5
    /**
     * A glint on an eye the lids cut is fitted to what is visible of it: it clears the edge by
     * `FIT_MARGIN` × the eye's horizontal radius, pushed at most `FIT_STEPS` times, each by
     * `FIT_PUSH` of what is missing, and fades out as its room falls under `FIT_FADE_FROM` of its
     * radius, over `FIT_FADE_BAND`.
     */
    const val FIT_MARGIN = 0.09
    const val FIT_STEPS = 8
    const val FIT_PUSH = 0.8
    const val FIT_FADE_FROM = 0.35
    const val FIT_FADE_BAND = 0.3
}

// ── Mouths ──────────────────────────────────────────────────────────────────────────────────────

/**
 * A mouth: a band about a centre line, 24 points in the eyes' order, so that any mouth morphs into
 * any other point by point. u runs −1 → 1 across: the centre line is
 * `curve·u² + tilt·u + wave·sin(freq·π·u + phase)` (curve > 0 turns the corners down), the top edge
 * `top·sin s` above it and the bottom edge `bottom·sin s` below, at x = w·u. With curve = wave = 0
 * and top = bottom it is an ellipse: the "o".
 */
internal data class MouthShape(
    val w: Double = 1.0,
    val curve: Double = 0.0,
    val tilt: Double = 0.0,
    val top: Double = 0.1,
    val bottom: Double = 0.1,
    val wave: Double = 0.0,
    val freq: Double = 2.0,
    val phase: Double = 0.0,
) {
    fun outline(): List<P> {
        fun mid(u: Double) = curve * u * u + tilt * u + wave * sin(freq * PI * u + phase)
        return List(EYE_POINTS) { i ->
            if (i <= TOP) {
                val s = PI * i / TOP
                val u = -cos(s)
                P(w * u, mid(u) - top * sin(s))
            } else {
                val s = PI * (i - TOP) / TOP
                val u = cos(s)
                P(w * u, mid(u) + bottom * sin(s))
            }
        }
    }
}

internal val MOUTH_BASE = MouthShape()

/** How an expression's mouth moves by itself, beside what its acts do to it (seconds and units), as the window's. */
internal sealed interface MouthMotion {
    data object Still : MouthMotion

    /** Pushed by so much of the gaze. */
    data class Follow(val follow: Double) : MouthMotion

    /** Asking: pops at the alert. */
    data class Pop(val from: Double, val duration: Double, val s: Double) : MouthMotion

    /** Error: its wave grows and drifts with the shake. */
    data class Wobble(val shake: Double) : MouthMotion

    /** Blocked: jitters with the fume's tremble. */
    data class Clench(val jitter: Double, val hz: Double) : MouthMotion

    /** Done: lets out a short breath after the hop ([DONE]). */
    data object Settle : MouthMotion
}

/** An expression's mouth: its resting shape, stroke weight, opacity and motion. */
internal class MouthDef(val shape: MouthShape, val weight: Double, val motion: MouthMotion = MouthMotion.Still, val alpha: Double = 1.0)

private fun mouthOf(expression: Expression): MouthDef =
    when (expression) {
        Expression.Awake -> MouthDef(MouthShape(w = 1.15, top = 0.1, bottom = 0.12, curve = -0.2), 1.05)
        Expression.Asleep -> MouthDef(MouthShape(w = 0.8, top = 0.5, bottom = 0.5), 1.0)
        Expression.Busy -> MouthDef(MouthShape(w = 1.8, top = 0.08, bottom = 0.08), 1.1, MouthMotion.Follow(0.8))
        Expression.Waiting -> MouthDef(MouthShape(w = 1.05, curve = -0.06), 1.1, MouthMotion.Follow(0.9))
        Expression.Unread -> MouthDef(MouthShape(w = 1.05, tilt = -0.18), 1.2)
        Expression.Asking -> MouthDef(MouthShape(w = 1.1, top = 1.25, bottom = 1.25), 1.1, MouthMotion.Pop(from = 0.45, duration = 0.38, s = 2.4))
        Expression.Error -> MouthDef(MouthShape(w = 2.3, curve = 0.95, top = 0.12, bottom = 0.12, wave = 0.3), 1.1, MouthMotion.Wobble(0.4))
        Expression.Blocked -> MouthDef(
            MouthShape(w = 1.75, curve = 0.25, top = 0.06, bottom = 0.06, wave = 0.11, freq = 4.0), 1.2,
            MouthMotion.Clench(jitter = 0.24, hz = 9.0),
        )
        Expression.Loading -> MouthDef(MouthShape(w = 0.7, top = 0.5, bottom = 0.5), 1.0)
        Expression.Offline -> MouthDef(MouthShape(w = 1.4, top = 0.04, bottom = 0.04), 0.8, alpha = 0.6)
        Expression.Done -> MouthDef(MouthShape(w = 1.4, top = 0.12, bottom = 0.16, curve = -0.27), 1.1, MouthMotion.Settle)
    }

private val mouthDefs by lazy { Expression.entries.map(::mouthOf) }

internal fun mouthDef(expression: Expression): MouthDef = mouthDefs[expression.ordinal]

/** The content squint: the lower lid's line in eye units, `y + curve·x²`, rising towards the centre. */
internal val SQUINT = doubleArrayOf(-0.55, 0.11)

/** What the whole face does in done, after the hop, as the window's (`DoneDef`): the mouth's breath, the lids' squint and the head's nod. */
internal class DoneDef(
    val squash: Double,
    val puffAt: Double,
    val puffFor: Double,
    val puffW: Double,
    val puffH: Double,
    val squint: Double,
    val squintAt: Double,
    val squintIn: Double,
    val nodAt: Double,
    val nodFor: Double,
    val nodPitch: Double,
    val nodBob: Double,
)

internal val DONE = DoneDef(
    squash = 0.6,
    puffAt = 0.78, puffFor = 0.5, puffW = 0.62, puffH = 0.34,
    squint = 0.75, squintAt = 0.8, squintIn = 0.5,
    nodAt = 0.85, nodFor = 0.75, nodPitch = 0.22, nodBob = 0.35,
)
