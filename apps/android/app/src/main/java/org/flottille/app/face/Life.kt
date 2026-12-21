package org.flottille.app.face

import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.pow
import kotlin.math.sin

/*
 * What a face is at a time, as the window's (`face/life.rs`): its expression's pose, a change
 * under way, the entry beat of the new expression, the blinks and the idle life. Time is in seconds
 * since the face was first drawn. [Life.draw] gives the outlines to paint, in the 32-unit square of
 * the head, and the head's transform. A mouth, when the look has one, is part of it: each
 * expression's own, with its own motion, mixed from the mouth on screen as the eyes are.
 */

private const val TAU = 2.0 * PI

/**
 * The numbers of a pose: yaw, pitch, roll, gx, gy, bob, hx, sx, sy, drop (the head and the gaze),
 * then lid, alpha, grey, weight, glint, load (the tones). A resting pose has `sx = sy = 1`; an
 * offset (the idle life, an entry beat) is added to it, zero where it says nothing.
 */
internal class Pose(val v: DoubleArray = DoubleArray(16)) {
    var yaw by Field(0)
    var pitch by Field(1)
    var roll by Field(2)
    var gx by Field(3)
    var gy by Field(4)
    var bob by Field(5)
    var hx by Field(6)
    var sx by Field(7)
    var sy by Field(8)
    var drop by Field(9)
    var lid by Field(10)
    var alpha by Field(11)
    var grey by Field(12)
    var weight by Field(13)
    var glint by Field(14)
    var load by Field(15)

    fun copy() = Pose(v.copyOf())

    class Field(private val at: Int) {
        operator fun getValue(pose: Pose, property: kotlin.reflect.KProperty<*>): Double = pose.v[at]

        operator fun setValue(pose: Pose, property: kotlin.reflect.KProperty<*>, value: Double) {
            pose.v[at] = value
        }
    }

    companion object {
        /** The head and gaze numbers come first, then the tones. */
        private const val HEAD = 10

        fun of(e: ExpressionDef): Pose {
            val l = e.look
            return Pose(
                doubleArrayOf(
                    l.yaw, l.pitch, l.roll, l.gx, l.gy, l.bob, l.hx, l.sx, l.sy, l.drop,
                    0.0, e.alpha, e.grey, e.weight, e.glint, l.load,
                ),
            )
        }

        /** `from` towards `to`: the head and gaze numbers by `kb`, the tones by `ks`, then `life` weighted by `ks` and `entry` on top. */
        fun mix(from: Pose, to: Pose, kb: Double, ks: Double, life: Pose, entry: Pose): Pose =
            Pose(DoubleArray(16) { i -> lerp(from.v[i], to.v[i], if (i < HEAD) kb else ks) + life.v[i] * ks + entry.v[i] })
    }
}

/** A mouth as a change mixes it: its outline about its centre, in units, its opacity and its stroke's weight. */
internal data class Mouth(val points: List<P>, val alpha: Double, val weight: Double) {
    fun mix(to: Mouth, ko: Double, ks: Double) = Mouth(
        points.zip(to.points) { p, q -> P(lerp(p.x, q.x, ko), lerp(p.y, q.y, ko)) },
        lerp(alpha, to.alpha, ks),
        lerp(weight, to.weight, ks),
    )
}

/** A mouth's shape moved, at a size: × (sx, sy), moved by (dx, dy), all × `detail.mouth`. */
private class Moved(var dx: Double = 0.0, var dy: Double = 0.0, var sx: Double = 1.0, var sy: Double = 1.0)

private fun mouthOf(shape: MouthShape, moved: Moved, alpha: Double, weight: Double, d: Detail): Mouth {
    val z = d.mouth
    return Mouth(
        shape.copy(wave = shape.wave * d.mouthWave).outline().map { P((it.x * moved.sx + moved.dx) * z, (it.y * moved.sy + moved.dy) * z) },
        alpha,
        weight * minOf(moved.sx, 1.0),
    )
}

/** A pose, the eye outline and the mouth it has. */
private class Target(val pose: Pose, val eye: List<P>, val mouth: Mouth)

private fun target(expression: Expression, d: Detail): Target {
    val e = expressionDef(expression)
    val m = mouthDef(expression)
    return Target(Pose.of(e), e.eye.outline(d.lid), mouthOf(m.shape, Moved(), m.alpha, m.weight, d))
}

/** What the face is at a time but the blink, and how far the change is: `ko` for the outlines, `ks` for the tones. */
private class Now(val pose: Pose, val eye: List<P>, val ko: Double, val ks: Double)

/**
 * A number of the look that eases to a new one from wherever it was, over `VARIANT` on smoothstep,
 * as the window's: the mouth turned on or off, done's face.
 */
private class Ease(var from: Double, var to: Double, var t0: Double = Double.NEGATIVE_INFINITY) {
    fun value(t: Double): Double = lerp(from, to, smoothstep((t - t0) / Timing.VARIANT))

    fun set(to: Double, t: Double, jump: Boolean) {
        if (to == this.to) return
        from = value(t)
        this.to = to
        t0 = if (jump) Double.NEGATIVE_INFINITY else t
    }

    fun running(t: Double): Boolean = t - t0 < Timing.VARIANT
}

/** The head's outline and where its eyes and its mouth sit, mixed as a whole when the head changes. */
internal data class Shape(val points: List<P>, val eyesY: Double, val spread: Double, val base: Double, val mouthY: Double) {
    fun mix(other: Shape, k: Double) = Shape(
        points.zip(other.points) { p, q -> P(lerp(p.x, q.x, k), lerp(p.y, q.y, k)) },
        lerp(eyesY, other.eyesY, k),
        lerp(spread, other.spread, k),
        lerp(base, other.base, k),
        lerp(mouthY, other.mouthY, k),
    )

    companion object {
        fun of(head: Head): Shape {
            val def = headDef(head)
            return Shape(def.outline(), def.eyesY, def.spread, def.base, def.mouthY)
        }
    }
}

/**
 * A value that eases to a new one from wherever it was: a head that morphs, a colour that changes,
 * over the kit's `COVER` on its ease-out, as the window's palette moves when the theme changes.
 */
private class Tween<T>(val from: T, val to: T, val t0: Double) {
    /** How far it is at `t`, eased, 0 to 1. */
    fun share(t: Double): Double = outCubic((t - t0) / Timing.COVER)

    fun running(t: Double): Boolean = t - t0 < Timing.COVER
}

private class Blink(var next: Double, var start: Double, var double: Boolean)

private const val ONE_BLINK = Timing.BLINK_CLOSE + Timing.BLINK_HOLD + Timing.BLINK_OPEN

/** One blink's lid, `d` seconds after it began. */
private fun oneBlink(d: Double): Double =
    when {
        d < 0.0 -> 0.0
        d < Timing.BLINK_CLOSE -> inCubic(d / Timing.BLINK_CLOSE)
        d < Timing.BLINK_CLOSE + Timing.BLINK_HOLD -> 1.0
        d < ONE_BLINK -> 1.0 - outCubic((d - Timing.BLINK_CLOSE - Timing.BLINK_HOLD) / Timing.BLINK_OPEN)
        else -> 0.0
    }

/** Where the eyes look and where the head follows: a saccade, then the head after it. */
private class Gaze(var from: P, var to: P, var headFrom: P, var t0: Double, var at: Double) {
    fun eyes(t: Double): P {
        val k = outBack((t - t0) / Timing.SACCADE, Timing.SACCADE_S)
        return P(lerp(from.x, to.x, k), lerp(from.y, to.y, k))
    }

    fun head(t: Double): P {
        val k = smoothstep((t - t0 - Timing.HEAD_FOLLOW_DELAY) / Timing.HEAD_FOLLOW)
        return P(lerp(headFrom.x, to.x, k), lerp(headFrom.y, to.y, k))
    }

    /** Looks at `to` from where the eyes are; gives where they were. */
    fun retarget(to: P, t: Double): P {
        headFrom = head(t)
        val now = eyes(t)
        from = now
        this.to = to
        t0 = t
        return now
    }
}

/** The state of an expression's idle life, drawn afresh at each change. */
private class Idling(
    val gaze: Gaze,
    var line: Int,
    var stop: Int,
    var stops: Int,
    var stopAt: Double,
    var eventAt: Double,
    var eventStart: Double,
    var phase: Double,
    var tiltAt: Double,
    var tilt: Triple<Double, Double, Double>,
    /** When a still face glances next. */
    var glanceAt: Double,
)

/** How long a glance moves: the head arrives after the eyes. */
private const val GLANCE = Timing.HEAD_FOLLOW_DELAY + Timing.HEAD_FOLLOW

/** How long a fume lasts from its tremble. */
private const val FUME_LENGTH = Timing.FUME_TREMBLE_TO + Timing.FUME_POP_RISE + Timing.FUME_POP_FALL

private fun fresh(rand: Rng, t: Double): Idling {
    val at = t + rand.within(doubleArrayOf(0.3, 1.2))
    val eventAt = t + rand.within(doubleArrayOf(2.0, 5.0))
    val tiltAt = t + rand.within(doubleArrayOf(3.0, 6.0))
    val zero = P(0.0, 0.0)
    return Idling(
        // Long settled: a fresh gaze is at rest where it is.
        gaze = Gaze(zero, zero, zero, t - GLANCE, at),
        line = 0, stop = 0, stops = 4, stopAt = t + 0.4,
        eventAt = eventAt, eventStart = -10.0, phase = 0.0, tiltAt = tiltAt, tilt = Triple(1.0, 1.0, t),
        glanceAt = t + rand.within(Timing.STILL_GLANCE_EVERY),
    )
}

/**
 * What a face's drawing is built from at one time: two equal sketches build the same drawing, so a
 * face whose sketch did not change keeps the drawing it has.
 */
class Sketch internal constructor(
    internal val pose: Pose,
    internal val eye: List<P>,
    internal val blink: Double,
    internal val shape: Shape,
    internal val rgb: DoubleArray,
    /** The time, while the loading's wave and shimmer move with it. */
    internal val wave: Double?,
    /** The mouth, and its share, while it shows. */
    internal val mouth: Pair<Mouth, Double>?,
) {
    override fun equals(other: Any?): Boolean =
        other is Sketch &&
            pose.v.contentEquals(other.pose.v) &&
            eye == other.eye &&
            blink == other.blink &&
            shape == other.shape &&
            rgb.contentEquals(other.rgb) &&
            wave == other.wave &&
            mouth == other.mouth

    override fun hashCode(): Int = pose.v.contentHashCode() * 31 + blink.hashCode()
}

/** What the face is drawn as at one time: outlines in the 32-unit square of the head, before the head's transform, which [place] applies. */
class Drawing internal constructor(
    val head: List<P>,
    /** The head's colour, 0–255 sRGB, and the opacity of the whole face. */
    val rgb: DoubleArray,
    val alpha: Double,
    /** The loading's shimmer: slices of the head and their white's opacity. */
    val shimmer: List<Pair<List<P>, Double>>,
    /** Each eye as filled and stroked. */
    val eyes: List<List<P>>,
    /** The glints, with their white's opacity and their eye. */
    val glints: List<Triple<List<P>, Double, Int>>,
    /** The mouth as filled and stroked, empty when there is none, and its ink's opacity. */
    val mouth: List<P>,
    val mouthAlpha: Double,
    /** The blink's lid. */
    val blink: Double,
    private val translate: P,
    /** How far the head is tilted, in degrees. */
    val roll: Double,
    private val scale: P,
    private val base: Double,
) {
    /** A point of the head's square where it is drawn: scaled and tilted about the base, moved. */
    fun place(p: P): P {
        val cx = 16.0
        val cy = base
        val x = (p.x - cx) * scale.x
        val y = (p.y - cy) * scale.y
        val r = Math.toRadians(roll)
        val s = sin(r)
        val c = cos(r)
        return P(cx + x * c - y * s + translate.x, cy + x * s + y * c + translate.y)
    }
}

/** Whether a still face glances now and then in `e`: its eyes are open and nothing else moves. */
private fun glancesWhenStill(e: Expression): Boolean =
    e == Expression.Thinking || e == Expression.Busy || e == Expression.Asking || e == Expression.Done ||
        e == Expression.Error || e == Expression.Awake

private fun sleepy(e: Expression): Boolean = e == Expression.Asleep || e == Expression.Offline

/** How long the entry beat of a change lasts. */
private fun entryLength(from: Expression, to: Expression): Double {
    val beat = when (to) {
        Expression.Done -> Timing.HOP_ANTICIPATE + Timing.HOP_RISE + Timing.HOP_FALL + Timing.HOP_LAND + Timing.HOP_SETTLE
        Expression.Error -> Timing.SHAKE
        Expression.Asking -> Timing.ALERT
        Expression.Blocked -> FUME_LENGTH
        else -> 0.0
    }
    return if (sleepy(from) && !sleepy(to)) maxOf(beat, Timing.WAKE) else beat
}

/** How much the fume's tremble is on, `d` seconds into it. */
private fun fumeOn(d: Double): Double =
    smoothstep((d - Timing.FUME_TREMBLE_FROM) / Timing.FUME_TREMBLE_IN) *
        (1.0 - smoothstep((d - Timing.FUME_TREMBLE_TO + Timing.FUME_TREMBLE_OUT) / Timing.FUME_TREMBLE_OUT))

/** The fume's puff, `d` seconds into it. */
private fun fumePop(d: Double): Double {
    val u = d - Timing.FUME_TREMBLE_TO
    return when {
        u < 0.0 -> 0.0
        u < Timing.FUME_POP_RISE -> smoothstep(u / Timing.FUME_POP_RISE)
        else -> 1.0 - outCubic((u - Timing.FUME_POP_RISE) / Timing.FUME_POP_FALL)
    }
}

/** The breath of asleep, shared by the head and its mouth, -1 to 1. */
private fun breath(t: Double, seed: Int): Double = sin(TAU * t / Timing.BREATH_PERIOD + Timing.BREATH_DRIFT * fbm(t * 0.12, seed + 5))

/** The blocked beat, `d` seconds in: a tremble while the eyes settle, then a quick puff. */
private fun fume(d: Double, phase: Double): Pose {
    val out = Pose()
    val on = fumeOn(d)
    if (on > 0.0) {
        out.yaw = Timing.FUME_YAW * sin(TAU * Timing.FUME_YAW_HZ * d + phase) * on
        out.roll = Timing.FUME_ROLL * sin(TAU * Timing.FUME_ROLL_HZ * d + 1.3 * phase) * on
    }
    val pop = fumePop(d)
    if (pop > 0.0) {
        out.sx = Timing.FUME_POP * pop
        out.sy = Timing.FUME_POP * pop
    }
    return out
}

/** What a change says on the way, `d` seconds after it began: offsets that are nothing at both ends. */
private fun entryBeat(from: Expression, to: Expression, d: Double): Pose {
    var out = Pose()
    if (d < 0.0) return out
    when (to) {
        Expression.Done -> {
            val a = Timing.HOP_ANTICIPATE
            val r = a + Timing.HOP_RISE
            val f = r + Timing.HOP_FALL
            val l = f + Timing.HOP_LAND
            val s = l + Timing.HOP_SETTLE
            var sy = 0.0
            var sx = 0.0
            var bob = 0.0
            if (d < a) {
                val e = smoothstep(d / a)
                sy = -0.12 * e
                sx = 0.08 * e
                bob = 0.4 * e
            } else if (d < r) {
                val e = outCubic((d - a) / Timing.HOP_RISE)
                sy = lerp(-0.12, 0.08, e)
                sx = lerp(0.08, -0.05, e)
                bob = lerp(0.4, -Timing.HOP_HEIGHT, e)
            } else if (d < f) {
                val e = inCubic((d - r) / Timing.HOP_FALL)
                sy = lerp(0.08, 0.0, e)
                sx = lerp(-0.05, 0.0, e)
                bob = lerp(-Timing.HOP_HEIGHT, 0.0, e)
            } else if (d < l) {
                val e = outCubic((d - f) / Timing.HOP_LAND)
                sy = -0.1 * e
                sx = 0.07 * e
            } else if (d < s) {
                val e = outBack((d - l) / Timing.HOP_SETTLE, 1.6)
                sy = lerp(-0.1, 0.0, e)
                sx = lerp(0.07, 0.0, e)
            }
            out.sy = sy
            out.sx = sx
            out.bob = bob
        }
        Expression.Error -> {
            val x = d / Timing.SHAKE
            if (x < 1.0) {
                val w = sin(TAU * Timing.SHAKE_HZ * d) * (1.0 - x).pow(2) * smoothstep(d / Timing.SHAKE_EASE_IN)
                out.hx = Timing.SHAKE_X * w
                out.roll = Timing.SHAKE_ROLL * w
            }
        }
        Expression.Asking -> {
            val x = d / Timing.ALERT
            if (x < 1.0) {
                val dip = if (x < 0.17) smoothstep(x / 0.17) else 1.0 - smoothstep((x - 0.17) / 0.2)
                val up = if (x < 0.17) 0.0 else bump((x - 0.17) / 0.83)
                out.sy = -0.05 * dip + 0.07 * up
                out.sx = 0.04 * dip - 0.03 * up
                out.bob = -1.3 * up
            }
        }
        Expression.Blocked -> out = fume(d, 0.0)
        else -> {}
    }
    if (sleepy(from) && !sleepy(to)) {
        val q = bump(d / Timing.WAKE)
        out.sy += 0.07 * q
        out.sx -= 0.03 * q
    }
    return out
}

/** Done's mouth, `d` seconds after done began: a puff or a press after the hop, wider on its squash, breathing when `live`. */
private fun settle(def: DoneDef, d: Double, t: Double, live: Boolean, seed: Int): MouthShape {
    var w = def.shape.w
    var top = def.shape.top
    var bottom = def.shape.bottom
    var curve = def.shape.curve
    def.press?.let { press ->
        val k = if (d < 0.0) 0.0 else 1.0 - smoothstep((d - press.at) / press.len)
        w *= lerp(1.0, press.a, k)
        top *= lerp(1.0, press.b, k)
        bottom *= lerp(1.0, press.b, k)
    }
    def.puff?.let { puff ->
        val k = if (d < 0.0) 0.0 else bump((d - puff.at) / puff.len)
        w = lerp(w, puff.a, k)
        top = lerp(top, puff.b, k)
        bottom = lerp(bottom, puff.b, k)
        curve *= 1.0 - k
    }
    val hop = if (d >= 0.0) entryBeat(Expression.Done, Expression.Done, d).sy else 0.0
    w *= 1.0 - def.squash * hop
    if (live) {
        val b = breath(t, seed)
        top *= 1.0 + def.breathe * b
        bottom *= 1.0 + def.breathe * b
        w *= 1.0 - def.narrow * b
    }
    return def.shape.copy(w = w, top = top, bottom = bottom, curve = curve)
}

/** What the rest of the face does in done, `d` seconds in (`still`: at rest). */
private class DoneFace(var pitch: Double = 0.0, var bob: Double = 0.0, var sy: Double = 0.0, val squint: Double)

private fun doneFace(def: DoneDef, d: Double, still: Boolean): DoneFace {
    val out = DoneFace(squint = def.squint * if (still) 1.0 else smoothstep((d - def.squintAt) / def.squintIn))
    if (still) return out
    def.nod?.let { nod ->
        val k = bump((d - nod.at) / nod.len)
        out.pitch += nod.a * k
        out.bob += nod.b * k
    }
    def.sigh?.let { sigh ->
        val k = bump((d - sigh.at) / sigh.len)
        out.sy -= sigh.a * k
        out.bob += sigh.b * k
    }
    return out
}

/** What a face is, over time. */
class Life(private val seed: Int, state: Expression, head: Head, rgb: DoubleArray, val size: FaceSize) {
    private val rand = Rng(seed)
    private val tuning = detail(size)
    var state: Expression = state
        private set
    private var prev = state
    private var from: Target
    private var to: Target
    private var t0 = -100.0
    private var len = 0.001
    private val blink: Blink
    private var idling: Idling
    private var head = Tween(Shape.of(head), Shape.of(head), Double.NEGATIVE_INFINITY)
    private var headNow = head
    private var colour = Tween(rgb, rgb, Double.NEGATIVE_INFINITY)

    /** The mouth's share, 0 (none) to 1, eased when it is turned on or off. */
    private val mouth = Ease(0.0, 0.0)

    /** Done's share of the face (its squint and nod), eased in on entering done and out on leaving it, and when done began. */
    private val done = Ease(if (state == Expression.Done) 1.0 else 0.0, if (state == Expression.Done) 1.0 else 0.0)
    private var doneT0 = -100.0

    init {
        val first = target(state, tuning)
        from = first
        to = first
        val next = if (expressionDef(state).blink != null) rand.within(doubleArrayOf(0.4, 2.5)) else Double.POSITIVE_INFINITY
        blink = Blink(next, -10.0, false)
        idling = fresh(rand, 0.0)
    }

    /** Changes to `state` at `t`, from what is on screen; `jump` (reduced motion) is there at once. */
    fun set(state: Expression, t: Double, alive: Boolean, jump: Boolean) {
        if (state == this.state) return
        val now = pose(t, false, alive)
        // The mouth starts from the mouth on screen, its own motion included.
        val mouth = mouthNow(t, false, alive, now, blinkValue(t))
        from = Target(now.pose, now.eye, mouth)
        prev = this.state
        this.state = state
        to = target(state, tuning)
        t0 = if (jump) -100.0 else t
        len = changeLength(prev, state)
        idling = fresh(rand, t)
        blink.next = if (expressionDef(state).blink != null) t + rand.within(doubleArrayOf(0.5, 1.8)) else Double.POSITIVE_INFINITY
        val isDone = state == Expression.Done
        if (isDone) doneT0 = t
        done.set(if (isDone) 1.0 else 0.0, t, jump)
    }

    /** Turns the mouth on or off at `t`: it grows in and fades in, or out, while the eyes rise or sink; `jump` is there at once. */
    fun setMouth(on: Boolean, t: Double, jump: Boolean) = mouth.set(if (on) 1.0 else 0.0, t, jump)

    /** Whether it has a mouth, or grows one. */
    fun mouthIs(on: Boolean): Boolean = mouth.to == if (on) 1.0 else 0.0

    fun setHead(head: Head, t: Double, jump: Boolean) {
        if (head == headNow) return
        headNow = head
        val now = this.head.from.mix(this.head.to, this.head.share(t))
        this.head = Tween(now, Shape.of(head), if (jump) Double.NEGATIVE_INFINITY else t)
    }

    fun setColour(rgb: DoubleArray, t: Double, jump: Boolean) {
        if (rgb.contentEquals(colour.to)) return
        val k = colour.share(t)
        val now = DoubleArray(3) { lerp(colour.from[it], colour.to[it], k) }
        colour = Tween(now, rgb, if (jump) Double.NEGATIVE_INFINITY else t)
    }

    /** Whether its head is [head], or morphs towards it. */
    fun headIs(head: Head): Boolean = head == headNow

    /** Whether its colour is [rgb], or eases towards it. */
    fun colourIs(rgb: DoubleArray): Boolean = rgb.contentEquals(colour.to)

    /** How far the change under way is, 0 to 1. */
    fun progress(t: Double): Double = clamp01((t - t0) / len)

    /** How far the head's last change is, 0 to 1. */
    fun headProgress(t: Double): Double = head.share(t)

    /**
     * Whether anything moves at `t` and needs the next frame. A still face moves only while it
     * changes, blinks or loads; an alive one too while its expression has an idle life.
     */
    fun moving(t: Double, alive: Boolean): Boolean {
        val e = expressionDef(state)
        val beat = entryLength(prev, state)
        val blinking = t - blink.start < ONE_BLINK + if (blink.double) Timing.BLINK_DOUBLE_GAP + ONE_BLINK else 0.0
        val stillLife = when (e.idle) {
            Idle.Fume -> fuming(t)
            Idle.Breathe -> breathing(t)
            else -> glancesWhenStill(state) && t - idling.gaze.t0 < GLANCE
        }
        return t - t0 < maxOf(len, beat) ||
            blinking ||
            stillLife ||
            head.running(t) ||
            colour.running(t) ||
            mouth.running(t) ||
            done.running(t) ||
            (mouth.to > 0.0 && t - doneT0 < DONE.def.length) ||
            to.pose.load > 0.0 ||
            (alive && e.idle != Idle.None) ||
            (alive && drifts())
    }

    /** Whether it moves for ever (an alive face's life, a loading), not only for a while. */
    fun endless(alive: Boolean): Boolean = to.pose.load > 0.0 || (alive && (expressionDef(state).idle != Idle.None || drifts()))

    /** Whether its mouth drifts with no idle life of its expression to draw it: offline's, on an alive face. */
    private fun drifts(): Boolean = mouth.to > 0.0 && mouthDef(state).motion is MouthMotion.Still

    /** When a still face's next event is due (a blink, a glance, a fume, a breath), if it has one. */
    fun nextEvent(): Double? {
        val e = expressionDef(state)
        val life = when {
            e.idle == Idle.Fume || e.idle == Idle.Breathe -> idling.eventAt
            glancesWhenStill(state) -> idling.glanceAt
            else -> Double.POSITIVE_INFINITY
        }
        val next = minOf(blink.next, life)
        return if (next.isFinite()) next else null
    }

    /** Everything the face is at `t` but the blink: what a change starts from. `still` is the expression at rest, with no life. */
    private fun pose(t: Double, still: Boolean, alive: Boolean): Now {
        if (still) return Now(to.pose, to.eye, 1.0, 1.0)
        val e = expressionDef(state)
        val x = (t - t0) / len
        val kb = if (e.calm) smoothstep(x) else inOutBack(x, Timing.POSE_C)
        val ko = if (e.calm) smoothstep(x) else outBack(x, Timing.SHAPE_S)
        val ks = smoothstep(x)
        var rollMul: Double? = null
        val life = if (alive) {
            val (pose, mul) = idle(t)
            rollMul = mul
            pose
        } else {
            stillLife(t)
        }
        val entry = entryBeat(prev, state, t - t0)
        val pose = Pose.mix(from.pose, to.pose, kb, ks, life, entry)
        // The asking tilt flips side now and then: a multiplier on the resting roll alone.
        rollMul?.let { pose.roll += to.pose.roll * (it - 1.0) * ks }
        val eye = from.eye.zip(to.eye) { p, q -> P(lerp(p.x, q.x, ko), lerp(p.y, q.y, ko)) }
        return Now(pose, eye, ko, ks)
    }

    /** The mouth on screen at `t`, before it grows in with its share: the expression's own, mixed in from the mouth on screen at the change. */
    private fun mouthNow(t: Double, still: Boolean, alive: Boolean, now: Now, blinkLid: Double): Mouth {
        val goal = mouthGoal(t, still, alive && !still, now.pose, blinkLid)
        return if (still) goal else from.mouth.mix(goal, now.ko, now.ks)
    }

    /** The expression's own mouth at `t`, with its motion (`live`: the idle part of it) and the blink's nudge. */
    private fun mouthGoal(t: Double, still: Boolean, live: Boolean, q: Pose, blinkLid: Double): Mouth {
        val def = mouthDef(state)
        var m = def.shape
        val moved = Moved()
        val since = t - t0
        val gx = q.gx.coerceIn(-1.0, 1.0)
        val load = clamp01(q.load)
        val s = seed
        if (!still) {
            when (val motion = def.motion) {
                is MouthMotion.Breathe -> {
                    // Still, the "o" opens with the slow breath now and then, as the head does.
                    val b = if (live) breath(t, s) else stillBreath(t)
                    m = m.copy(top = m.top * (1.0 + motion.open * b), bottom = m.bottom * (1.0 + motion.open * b), w = m.w * (1.0 - motion.narrow * b))
                }
                is MouthMotion.Purse -> {
                    moved.dx = motion.follow * gx
                    if (live) {
                        val p = smoothstep((fbm(t * motion.rate, s + 21) - motion.from) / motion.band)
                        m = m.copy(
                            w = lerp(m.w, motion.pursedW, p),
                            top = lerp(m.top, motion.pursedH, p),
                            bottom = lerp(m.bottom, motion.pursedH, p),
                            tilt = m.tilt * (1.0 - p),
                        )
                    }
                }
                is MouthMotion.Mutter -> {
                    moved.dx = motion.follow * gx
                    if (live) {
                        val k = bump((t - idling.gaze.t0) / motion.tick)
                        m = m.copy(top = m.top + motion.open * k, bottom = m.bottom + motion.open * k, w = m.w * (1.0 - motion.narrow * k))
                    }
                }
                is MouthMotion.Pop -> {
                    var scale = lerp(motion.from, 1.0, outBack(since / motion.duration, motion.s))
                    if (live) {
                        val flipped = idling.tilt.third
                        if (flipped > t0) scale *= 1.0 + motion.flip * bump((t - flipped) / motion.flipDuration)
                        val b = sin(TAU * t / motion.breath)
                        m = m.copy(top = m.top * (1.0 + motion.breathe * b), bottom = m.bottom * (1.0 + motion.breathe * b))
                    }
                    moved.sx = scale
                    moved.sy = scale
                }
                is MouthMotion.Still -> if (live) {
                    m = m.copy(w = m.w * (1.0 - motion.narrow * (0.5 - 0.5 * cos(TAU * t / motion.period))))
                }
                is MouthMotion.Ride -> {
                    val phase = TAU * (t / Timing.WAVE_PERIOD - motion.lag)
                    val opened = 1.0 + load * motion.open * -sin(phase)
                    m = m.copy(top = m.top * opened, bottom = m.bottom * opened)
                    moved.dy = load * motion.bob * Timing.WAVE_AMPLITUDE * sin(phase)
                }
                is MouthMotion.Wobble -> {
                    var wave = m.wave
                    val x = since / Timing.SHAKE
                    if (x < 1.0) wave += motion.shake * (1.0 - x).pow(2) * smoothstep(since / Timing.SHAKE_EASE_IN)
                    if (live) {
                        val y = (t - idling.eventStart) / motion.trembleFor
                        if (y > 0.0 && y < 1.0) wave += motion.tremble * (1.0 - y).pow(2)
                    }
                    m = m.copy(wave = wave, phase = TAU * motion.drift * mouthClock(t, live))
                }
                is MouthMotion.Clench -> {
                    // The fume at rest, a still face's too: its head fumes.
                    val u = t - idling.eventStart + Timing.FUME_TREMBLE_FROM
                    val on = maxOf(fumeOn(since), 0.7 * fumeOn(u))
                    val pop = maxOf(fumePop(since), 0.6 * fumePop(u))
                    m = m.copy(wave = m.wave + motion.jitter * on, phase = TAU * motion.jitterHz * mouthClock(t, live), w = m.w * (1.0 - motion.squeeze * pop))
                    moved.dy = motion.press * on
                }
                MouthMotion.Settle -> m = settle(DONE.def, since, t, live, s + 3)
            }
            moved.dy += Timing.MOUTH_BLINK_NUDGE * blinkLid
            moved.sy *= 1.0 - Timing.MOUTH_BLINK_SQUASH * blinkLid
        }
        return mouthOf(m, moved, def.alpha, def.weight, tuning)
    }

    /** The clock of a mouth's drift and jitter: the face's own when alive; on a still face, the change's, stopped when its entry beat ends. */
    private fun mouthClock(t: Double, live: Boolean): Double = if (live) t else (t - t0).coerceIn(0.0, entryLength(prev, state))

    /** The blink's lid at `t`. Blinks belong to the face, not the state: a change never cuts one. */
    private fun blinkAt(t: Double): Double {
        val b = expressionDef(state).blink
        if (b != null && t >= blink.next) {
            blink.start = t
            blink.double = rand.next() < b.double
            blink.next = t + lerp(b.between[0], b.between[1], rand.next().pow(Timing.BLINK_INTERVAL_BIAS))
        }
        return blinkValue(t)
    }

    /** The blink's lid at `t`, drawing no new blink. */
    private fun blinkValue(t: Double): Double {
        val d = t - blink.start
        val second = if (blink.double) oneBlink(d - (ONE_BLINK + Timing.BLINK_DOUBLE_GAP)) else 0.0
        return maxOf(oneBlink(d), second)
    }

    /** The idle life of the expression at `t`, as offsets to its resting pose, and the asking tilt's multiplier. */
    private fun idle(t: Double): Pair<Pose, Double?> {
        val e = expressionDef(state)
        val s = seed
        val out = Pose()
        var rollMul: Double? = null
        // A living face is never quite still: a drift of roll and gaze on smooth noise.
        if (e.idle != Idle.None && e.idle != Idle.Breathe) {
            out.roll = 0.8 * fbm(t * 0.35, s + 1)
            out.gx = 0.05 * fbm(t * 0.5, s + 2)
            out.gy = 0.04 * fbm(t * 0.5, s + 3)
        }
        val blinks = e.blink != null
        when (e.idle) {
            Idle.Breathe -> {
                val b = breath(t, s)
                out.sy = 0.028 * b
                out.sx = -0.012 * b
                out.bob = -0.3 * b
                out.pitch = 0.04 * b
                out.roll = 0.6 * fbm(t * 0.08, s + 6)
            }
            Idle.Ponder -> {
                saccade(t, doubleArrayOf(-0.5, 0.28), doubleArrayOf(-0.35, 0.3), doubleArrayOf(1.6, 4.2), blinks)
                val g = idling.gaze.eyes(t)
                val h = idling.gaze.head(t)
                out.gx += g.x
                out.gy += g.y
                out.yaw = h.x * 0.45
                out.pitch = h.y * 0.25
            }
            Idle.Scan -> {
                val l = idling
                if (t >= l.stopAt) {
                    l.stop += 1
                    if (l.stop > l.stops) {
                        l.stop = 0
                        l.line = (l.line + 1) % 4
                        l.stops = 3 + floor(rand.next() * 3.0).toInt()
                    }
                    l.stopAt = t + if (l.stop == 0) 0.36 else rand.within(doubleArrayOf(0.22, 0.45))
                    val to = P(-0.6 + 1.2 * l.stop / l.stops, -0.15 + 0.12 * l.line)
                    l.gaze.retarget(to, t)
                }
                val g = l.gaze.eyes(t)
                val h = l.gaze.head(t)
                out.gx += g.x
                out.gy += g.y
                out.yaw = h.x * 0.2
            }
            Idle.Ask -> {
                out.bob = 0.3 * fbm(t * 0.4, s + 7)
                fun tilt(v: Triple<Double, Double, Double>) = lerp(v.first, v.second, inOutBack((t - v.third) / 0.7, 1.0))
                if (t >= idling.tiltAt) {
                    val now = tilt(idling.tilt)
                    idling.tilt = Triple(now, -idling.tilt.second, t)
                    idling.tiltAt = t + rand.within(doubleArrayOf(3.5, 7.5))
                }
                rollMul = tilt(idling.tilt)
                saccade(t, doubleArrayOf(-0.2, 0.2), doubleArrayOf(-0.15, 0.05), doubleArrayOf(1.2, 3.0), blinks)
                val g = idling.gaze.eyes(t)
                out.gx += g.x
                out.gy += g.y
            }
            Idle.Sway -> {
                out.roll += 2.5 * fbm(t * 0.3, s + 8)
                out.bob = 0.3 * fbm(t * 0.45, s + 9)
            }
            Idle.Tremble -> {
                if (t >= idling.eventAt) {
                    idling.eventStart = t
                    idling.eventAt = t + rand.within(doubleArrayOf(3.0, 6.5))
                }
                val x = (t - idling.eventStart) / 0.45
                if (x > 0.0 && x < 1.0) {
                    val w = sin(6.0 * PI * x) * (1.0 - x).pow(2)
                    out.hx = 0.5 * w
                    out.roll += 1.5 * w
                }
            }
            Idle.Fume -> {
                val f = fumeAgain(t)
                out.yaw += f.yaw
                out.roll += f.roll
                out.sx += f.sx
                out.sy += f.sy
            }
            Idle.Wave -> out.sy = 0.015 * sin(TAU * t / Timing.WAVE_PERIOD)
            Idle.Glance -> {
                val g = glance(t)
                out.gx += g.gx
                out.gy += g.gy
                out.yaw = g.yaw
                out.pitch = g.pitch
                out.roll += g.roll
            }
            Idle.None -> {}
        }
        return out to rollMul
    }

    /** Blocked's fume at rest, every 2.6 to 5 s: a smaller tremble and puff than its entry's. */
    private fun fumeAgain(t: Double): Pose {
        if (t >= idling.eventAt) {
            idling.eventStart = t
            idling.eventAt = t + rand.within(Timing.FUME_EVERY)
            idling.phase = rand.next() * TAU
        }
        val out = Pose()
        val d = t - idling.eventStart + Timing.FUME_TREMBLE_FROM
        if (d < FUME_LENGTH) {
            val f = fume(d, idling.phase)
            out.yaw = f.yaw * 0.7
            out.roll = f.roll * 0.7
            out.sx = f.sx * 0.6
            out.sy = f.sy * 0.6
        }
        return out
    }

    /** Whether the fume at rest is under way at `t`. */
    private fun fuming(t: Double): Boolean = t - idling.eventStart + Timing.FUME_TREMBLE_FROM < FUME_LENGTH

    /** Asleep and still, one slow breath every 7 to 13 s: in and out, nothing at both ends. */
    private fun breatheAgain(t: Double): Pose {
        if (t >= idling.eventAt) {
            idling.eventStart = t
            idling.eventAt = t + rand.within(Timing.STILL_BREATH_EVERY)
        }
        val out = Pose()
        val b = stillBreath(t)
        if (b > 0.0) {
            out.sy = 0.028 * b
            out.sx = -0.012 * b
            out.bob = -0.3 * b
            out.pitch = 0.04 * b
        }
        return out
    }

    /** A still face's slow breath at `t`, as deep as an alive face's: from its bottom (0) to its top (2) and back. */
    private fun stillBreath(t: Double): Double =
        if (breathing(t)) 2.0 * bump((t - idling.eventStart) / Timing.BREATH_PERIOD) else 0.0

    /** Whether a still face's breath is under way at `t`. */
    private fun breathing(t: Double): Boolean {
        val d = t - idling.eventStart
        return d >= 0.0 && d < Timing.BREATH_PERIOD
    }

    /**
     * The life of a still face: no drift and no breathing, which would draw every frame, but now
     * and then a glance with the head following (an expression with open eyes), the fume
     * (blocked) or a slow breath (asleep). Between them it is at rest.
     */
    private fun stillLife(t: Double): Pose {
        val e = expressionDef(state)
        return when {
            e.idle == Idle.Fume -> fumeAgain(t)
            e.idle == Idle.Breathe -> breatheAgain(t)
            glancesWhenStill(state) -> glance(t)
            else -> Pose()
        }
    }

    /** A glance now and then, every 3 to 8 s: the eyes elsewhere, the head following and tilting. */
    private fun glance(t: Double): Pose {
        val out = Pose()
        if (t >= idling.glanceAt) {
            val to = P(rand.within(Timing.STILL_GLANCE_AREA[0]), rand.within(Timing.STILL_GLANCE_AREA[1]))
            idling.gaze.retarget(to, t)
            idling.glanceAt = t + rand.within(Timing.STILL_GLANCE_EVERY)
        }
        val g = idling.gaze.eyes(t)
        val h = idling.gaze.head(t)
        out.gx = g.x
        out.gy = g.y
        out.yaw = h.x * 0.45
        out.pitch = h.y * 0.25
        out.roll = h.x * Timing.STILL_GLANCE_ROLL
        return out
    }

    /** A glance to a point drawn within the area, every `every` seconds; a wide one may bring a blink. */
    private fun saccade(t: Double, areaX: DoubleArray, areaY: DoubleArray, every: DoubleArray, blinks: Boolean) {
        if (t < idling.gaze.at) return
        val to = P(rand.within(areaX), rand.within(areaY))
        val now = idling.gaze.retarget(to, t)
        idling.gaze.at = t + rand.within(every)
        if (blinks && hypot(to.x - now.x, to.y - now.y) > 0.5 && rand.next() < Timing.BLINK_ON_SACCADE && t - blink.start > 0.6) {
            blink.next = t
        }
    }

    /**
     * The face at `t`. `still` draws the expression at rest (reduced motion: no blink, no life,
     * the loading at rest); `alive` adds the idle life.
     */
    fun draw(t: Double, still: Boolean, alive: Boolean): Drawing = build(sketch(t, still, alive))

    /**
     * What the face is at `t`, cheaply: the numbers its drawing is built from. The life moves on
     * (blinks drawn, glances retargeted) as it is asked. Two equal sketches build the same drawing.
     */
    fun sketch(t: Double, still: Boolean, alive: Boolean): Sketch {
        val now = pose(t, still, alive)
        val blinkLid = if (still) 0.0 else blinkAt(t)
        val share = if (still) mouth.to else mouth.value(t)
        val mouthShown = if (share > 0.0) mouthNow(t, still, alive, now, blinkLid) to share else null
        val q = now.pose.copy()
        var eyeShape = now.eye
        // Done's face (with a mouth): the head nods or sighs, the lower lids rise into a squint.
        val doneShare = share * if (still) done.to else done.value(t)
        if (doneShare > 1e-4) {
            val f = doneFace(DONE.def, t - doneT0, still)
            q.pitch += doneShare * f.pitch
            q.bob += doneShare * f.bob
            q.sy += doneShare * f.sy
            val squint = doneShare * f.squint
            if (squint > 1e-4) {
                eyeShape = eyeShape.map { P(it.x, it.y - squint * maxOf(it.y - (DONE_SQUINT[0] + DONE_SQUINT[1] * it.x * it.x), 0.0)) }
            }
        }
        val shape = if (still) head.to else head.from.mix(head.to, head.share(t))
        val base = if (still) {
            colour.to
        } else {
            val k = colour.share(t)
            DoubleArray(3) { lerp(colour.from[it], colour.to[it], k) }
        }
        // The time moves the drawing only through the loading's wave and shimmer.
        val wave = if (still || clamp01(q.load) < 0.001) null else t
        return Sketch(q, eyeShape, blinkLid, shape, base, wave, mouthShown)
    }

    /** The drawing of [sketch]: the outlines, smoothed, stroked and clipped, which costs. */
    fun build(sketch: Sketch): Drawing {
        val q = sketch.pose
        val eyeShape = sketch.eye
        val blinkLid = sketch.blink
        val shape = sketch.shape
        val base = sketch.rgb
        val still = sketch.wave == null
        val t = sketch.wave ?: 0.0
        val d = tuning
        val lid = clamp01(q.lid + blinkLid)
        val grey = clamp01(q.grey)
        val rgb = DoubleArray(3) { lerp(base[it], NEUTRAL[it], grey) }

        val yaw = (q.yaw * d.gain).coerceIn(-1.0, 1.0)
        val pitch = (q.pitch * d.gain).coerceIn(-1.0, 1.0)
        val roll = q.roll * d.gain
        val gx = q.gx.coerceIn(-1.0, 1.0)
        val gy = q.gy.coerceIn(-1.0, 1.0)
        val headOutline = smooth(shape.points)
        val share = sketch.mouth?.second ?: 0.0

        // Loading: the wave moves the round eyes up and down, the right one a beat behind.
        val load = clamp01(q.load)
        val waving = !still
        fun wave(side: Double): Double {
            if (!waving) return 0.0
            val lag = if (side > 0.0) Timing.WAVE_RIGHT_LAG else 0.0
            return load * Timing.WAVE_AMPLITUDE * sin(TAU * (t / Timing.WAVE_PERIOD - lag))
        }

        val rx = 0.5 * (eyeShape.maxOf { it.x } - eyeShape.minOf { it.x }) * d.eye
        val width = maxOf(lerp(q.weight, CLOSED_WEIGHT, lid), 0.1) * d.weight
        val eyes = ArrayList<List<P>>(2)
        val glints = ArrayList<Triple<List<P>, Double, Int>>()
        for ((slot, side) in listOf(-1.0, 1.0).withIndex()) {
            val cx = 16.0 + side * shape.spread * d.spread + yaw * 1.6 + gx * 1.6
            val cy = shape.eyesY - Timing.MOUTH_EYES_UP * share + pitch * 1.6 + gy * 1.3 + q.drop + wave(side)
            val scaled = eyeShape.map { P(it.x * side * d.eye, it.y * d.eye) }
            val lo = scaled.minOf { it.y }
            val hi = scaled.maxOf { it.y }
            val mid = lo + 0.62 * (hi - lo)
            val outline = smooth(scaled.map { P(cx + it.x, cy + mid + (it.y - mid) * (1.0 - lid)) })
            eyes.add(grow(outline, width))

            // The glints: up and right on the round eye, sliding a little against the gaze,
            // smaller as the lids close, fitted to what the lids leave of the eye (fitGlint):
            // moved off the edge, shrunk to the room left, faded when too little shows. Never a
            // sliver cut by a lid.
            val gcx = cx
            val gcy = cy + mid * lid
            val ry = rx * 1.03 * (1.0 - lid)
            val amount = clamp01(q.glint)
            val size = lerp(Glint.DIM_SIZE, 1.0, amount) * maxOf(q.glint, 1.0) * d.glint
            val open = (1.0 - lid).pow(Glint.LID_POWER)
            val show = if (d.glint > 0.0) Glint.OPACITY * amount * clamp01(open * 3.0) else 0.0
            val r = rx * Glint.RADIUS * size * open
            val fx = gx * Glint.FOLLOW
            val fy = gy * Glint.FOLLOW
            val margin = rx * Glint.FIT_MARGIN
            if (show > 0.0 && r > 0.0) {
                val main = fitGlint(outline, P(gcx + rx * (Glint.AT[0] - fx), gcy + ry * (Glint.AT[1] - fy)), r, margin)
                glints.add(Triple(circle(main.centre, main.radius), show * main.shown, slot))
                if (d.glint2) {
                    val at = P(gcx + rx * (Glint.SECOND_AT[0] - fx), gcy + ry * (Glint.SECOND_AT[1] - fy))
                    val second = fitGlint(outline, at, r * Glint.SECOND_RADIUS, margin)
                    glints.add(Triple(circle(second.centre, second.radius), show * Glint.SECOND_OPACITY * second.shown, slot))
                }
            }
        }

        // The mouth: inside the head's transform, so it turns, tilts, bobs and squashes with it; it grows in with its share.
        var mouthOutline: List<P> = emptyList()
        var mouthAlpha = 0.0
        sketch.mouth?.let { (m, mouthShare) ->
            val shown = clamp01(mouthShare * m.alpha)
            if (shown > 0.001) {
                val grown = lerp(Timing.MOUTH_GROW_FROM, 1.0, mouthShare)
                val mx = 16.0 + yaw * 1.6 + gx * 0.6
                val my = shape.mouthY + pitch * 2.2
                val width = maxOf(m.weight * grown, 0.1) * d.weight
                mouthOutline = grow(smooth(m.points.map { P(mx + it.x * grown, my + it.y * grown) }), width)
                mouthAlpha = shown
            }
        }

        // The shimmer: a soft band along the diagonal that crosses the head, cut to it.
        val shimmer = ArrayList<Pair<List<P>, Double>>()
        if (load > 0.001) {
            val slices = 16
            val u = if (!waving) 0.5 else ((t / Timing.SHIMMER) % 1.0 + 1.0) % 1.0
            val k = 0.5 - 0.5 * cos(PI * u)
            val c = lerp(-6.0, 38.0, k)
            val w = Timing.SHIMMER_WIDTH / 2.0
            for (i in 0 until slices) {
                val a = i.toDouble() / slices
                val b = (i + 1).toDouble() / slices
                val middle = (a + b) / 2.0
                val opacity = Timing.SHIMMER_ALPHA * load * (1.0 - abs(2.0 * middle - 1.0))
                val slice = band(headOutline, c - w + 2.0 * w * a, c - w + 2.0 * w * b)
                if (slice.isNotEmpty()) shimmer.add(slice to opacity)
            }
        }

        return Drawing(
            head = headOutline,
            rgb = rgb,
            alpha = clamp01(q.alpha),
            shimmer = shimmer,
            eyes = eyes,
            glints = glints,
            mouth = mouthOutline,
            mouthAlpha = mouthAlpha,
            blink = blinkLid,
            translate = P(q.hx + yaw * 0.5, q.bob + pitch * 0.6),
            roll = roll,
            scale = P(q.sx, q.sy),
            base = shape.base,
        )
    }
}
