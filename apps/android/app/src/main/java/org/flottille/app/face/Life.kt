package org.flottille.app.face

import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.pow
import kotlin.math.sign
import kotlin.math.sin

/*
 * What a face is at a time, as the window's (`flottille-face`'s `life.rs`): its expression's pose, a change
 * under way, the entry beat of the new expression, the blinks and the acts it lives by (Acts.kt).
 * Time is in seconds since the face was first drawn. [Life.draw] gives the outlines to paint, in
 * the 32-unit square of the head, and the head's transform. A mouth, when the look has one, is part
 * of it: each expression's own, mixed from the mouth on screen as the eyes are.
 */

private const val TAU = 2.0 * PI

private operator fun DoubleArray.get(key: Key): Double = this[key.ordinal]

private operator fun DoubleArray.set(key: Key, value: Double) {
    this[key.ordinal] = value
}

private fun poseOf(e: ExpressionDef): DoubleArray = DoubleArray(POSE_KEYS).also { p ->
    val l = e.look
    p[Key.Yaw] = l.yaw
    p[Key.Pitch] = l.pitch
    p[Key.Roll] = l.roll
    p[Key.Gx] = l.gx
    p[Key.Gy] = l.gy
    p[Key.Bob] = l.bob
    p[Key.Sx] = 1.0
    p[Key.Sy] = l.sy
    p[Key.Drop] = l.drop
    p[Key.Alpha] = e.alpha
    p[Key.Grey] = e.grey
    p[Key.Weight] = e.weight
    p[Key.Glint] = e.glint
    p[Key.Squint] = l.squint
    p[Key.EyL] = l.left
    p[Key.EyR] = l.right
}

private fun mixPoints(from: List<P>, to: List<P>, k: Double): List<P> =
    List(from.size) { i -> P(lerp(from[i].x, to[i].x, k), lerp(from[i].y, to[i].y, k)) }

/** A mouth as a change mixes it: its outline about its centre, in units, its opacity and its stroke's weight. */
internal data class Mouth(val points: List<P>, val alpha: Double, val weight: Double)

/** A pose, the eye outline and the mouth it has. */
private class Target(val pose: DoubleArray, val eye: List<P>, val mouth: Mouth)

private fun target(expression: Expression, d: Detail): Target {
    val e = expressionDef(expression)
    val m = mouthDef(expression)
    val points = m.shape.copy(wave = m.shape.wave * d.mouthWave).outline().map { P(it.x * d.mouth, it.y * d.mouth) }
    return Target(poseOf(e), e.eye.outline(d.lid), Mouth(points, m.alpha, m.weight))
}

/** What the face is at a time but the blink: its pose, its eyes, what its act does to its mouth, and how far the change is, `ko` for the outlines, `ks` for the tones. */
private class Now(val pose: DoubleArray, val eye: List<P>, val act: DoubleArray, val ko: Double, val ks: Double)

/** A number of the look that eases to a new one from wherever it was, over [len] on smoothstep, as the window's: the mouth turned on or off, done's face, a tired one that sinks. */
private class Ease(var from: Double, private val len: Double) {
    var to = from
    private var t0 = Double.NEGATIVE_INFINITY

    fun value(t: Double): Double = lerp(from, to, smoothstep((t - t0) / len))

    fun set(to: Double, t: Double, jump: Boolean) {
        if (to == this.to) return
        from = value(t)
        this.to = to
        t0 = if (jump) Double.NEGATIVE_INFINITY else t
    }

    fun running(t: Double): Boolean = t - t0 < len
}

/** The head's outline and where its eyes and its mouth sit, mixed as a whole when the head changes. */
internal data class Shape(val points: List<P>, val eyesY: Double, val spread: Double, val base: Double, val mouthY: Double) {
    fun mix(other: Shape, k: Double) = Shape(
        mixPoints(points, other.points, k),
        lerp(eyesY, other.eyesY, k),
        lerp(spread, other.spread, k),
        lerp(base, other.base, k),
        lerp(mouthY, other.mouthY, k),
    )

    /** The y of its upper edge at [x]. */
    fun topAt(x: Double): Double {
        var top = Double.POSITIVE_INFINITY
        for (i in points.indices) {
            val a = points[i]
            val b = points[(i + 1) % points.size]
            if ((a.x - x) * (b.x - x) <= 0.0 && a.x != b.x) top = minOf(top, lerp(a.y, b.y, (x - a.x) / (b.x - a.x)))
        }
        return top
    }

    /** Its half width at [y]. */
    fun halfAt(y: Double): Double {
        var half = 0.0
        for (i in points.indices) {
            val a = points[i]
            val b = points[(i + 1) % points.size]
            if ((a.y - y) * (b.y - y) <= 0.0 && a.y != b.y) half = maxOf(half, abs(lerp(a.x, b.x, (y - a.y) / (b.y - a.y)) - 16.0))
        }
        return half
    }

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

/** The face's blinks: which eye ([late], 0 the left one) blinks [lag] seconds after the other. */
private class Blink(var next: Double) {
    var start = -10.0
    var double = false
    var late = 1
    var lag = 0.0

    private fun lid(d: Double): Double = maxOf(oneBlink(d), if (double) oneBlink(d - (ONE_BLINK + Timing.BLINK_DOUBLE_GAP)) else 0.0)

    /** The lid of the eye [slot] at [t]. */
    fun lid(slot: Int, t: Double): Double = lid(t - start - if (slot == late) lag else 0.0)

    fun running(t: Double): Boolean = t - start < ONE_BLINK + (if (double) Timing.BLINK_DOUBLE_GAP + ONE_BLINK else 0.0) + lag
}

private val AHEAD = P(0.0, 0.0)

/** Where the eyes look and where the head follows: a saccade, then the head after it. */
private class Gaze(var t0: Double) {
    private var from = AHEAD
    private var to = AHEAD
    private var headFrom = AHEAD

    fun eyes(t: Double): P {
        val k = outBack((t - t0) / Timing.SACCADE, Timing.SACCADE_S)
        return P(lerp(from.x, to.x, k), lerp(from.y, to.y, k))
    }

    fun head(t: Double): P {
        val k = smoothstep((t - t0 - Timing.HEAD_FOLLOW_DELAY) / Timing.HEAD_FOLLOW)
        return P(lerp(headFrom.x, to.x, k), lerp(headFrom.y, to.y, k))
    }

    /** Looks at `to` from where the eyes are. */
    fun retarget(to: P, t: Double) {
        headFrom = head(t)
        from = eyes(t)
        this.to = to
        t0 = t
    }
}

/** How long the start of a change moves at the most, but done's: blocked's fume. */
private const val STARTS = Timing.FUME_TREMBLE_TO + Timing.FUME_POP_RISE + Timing.FUME_POP_FALL

/** How long a glance moves: the head arrives after the eyes. */
private const val GLANCE = Timing.HEAD_FOLLOW_DELAY + Timing.HEAD_FOLLOW

/**
 * What a face's drawing is built from at one time: two equal sketches build the same drawing, so a
 * face whose sketch did not change keeps the drawing it has.
 */
class Sketch internal constructor(
    internal val pose: DoubleArray,
    internal val eye: List<P>,
    /** Each eye's lid of the blink. */
    internal val left: Double,
    internal val right: Double,
    internal val shape: Shape,
    internal val rgb: DoubleArray,
    /** The mouth, and its share, while it shows. */
    internal val mouth: Pair<Mouth, Double>?,
) {
    override fun equals(other: Any?): Boolean =
        other is Sketch &&
            pose.contentEquals(other.pose) &&
            left == other.left &&
            right == other.right &&
            rgb.contentEquals(other.rgb) &&
            mouth == other.mouth &&
            eye == other.eye &&
            shape == other.shape

    override fun hashCode(): Int = pose.contentHashCode() * 31 + left.hashCode()
}

/** What the face is drawn as at one time: outlines in the 32-unit square of the head, before the head's transform, which [place] applies. */
class Drawing internal constructor(
    val head: List<P>,
    /** The head's colour, 0–255 sRGB, and the opacity of the whole face. */
    val rgb: DoubleArray,
    val alpha: Double,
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
    /**
     * The head as it is filled, even-odd: whole, or, of a face that lets what is behind it show, with
     * its eyes and its mouth cut out of it, so that they are as dim as it is and not dimmer.
     */
    fun ground(): List<List<P>> = if (alpha < 1.0) listOf(head) + eyes + listOf(mouth).filter { it.isNotEmpty() } else listOf(head)

    /** The mouth's colour, 0–255 sRGB, and its opacity: over a head cut out under it, its ink is mixed with the head's colour. */
    fun mouthInk(): Pair<DoubleArray, Double> =
        if (alpha < 1.0) DoubleArray(3) { lerp(rgb[it], EYE_INK[it], mouthAlpha) } to 1.0 else EYE_INK to mouthAlpha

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

private fun sleepy(e: Expression): Boolean = e == Expression.Asleep || e == Expression.Offline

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

/** What a change says on the way, `d` seconds after it began: offsets that are nothing at both ends. */
private fun entryBeat(from: Expression, to: Expression, d: Double): DoubleArray {
    val out = DoubleArray(POSE_KEYS)
    if (d < 0.0) return out
    when (to) {
        Expression.Done -> {
            val a = Timing.HOP_ANTICIPATE
            val r = a + Timing.HOP_RISE
            val f = r + Timing.HOP_FALL
            val l = f + Timing.HOP_LAND
            val s = l + Timing.HOP_SETTLE
            if (d < a) {
                val e = smoothstep(d / a)
                out[Key.Sy] = -0.12 * e
                out[Key.Sx] = 0.08 * e
                out[Key.Bob] = 0.4 * e
            } else if (d < r) {
                val e = outCubic((d - a) / Timing.HOP_RISE)
                out[Key.Sy] = lerp(-0.12, 0.08, e)
                out[Key.Sx] = lerp(0.08, -0.05, e)
                out[Key.Bob] = lerp(0.4, -Timing.HOP_HEIGHT, e)
            } else if (d < f) {
                val e = inCubic((d - r) / Timing.HOP_FALL)
                out[Key.Sy] = lerp(0.08, 0.0, e)
                out[Key.Sx] = lerp(-0.05, 0.0, e)
                out[Key.Bob] = lerp(-Timing.HOP_HEIGHT, 0.0, e)
            } else if (d < l) {
                val e = outCubic((d - f) / Timing.HOP_LAND)
                out[Key.Sy] = -0.1 * e
                out[Key.Sx] = 0.07 * e
            } else if (d < s) {
                val e = outBack((d - l) / Timing.HOP_SETTLE, 1.6)
                out[Key.Sy] = lerp(-0.1, 0.0, e)
                out[Key.Sx] = lerp(0.07, 0.0, e)
            }
        }
        Expression.Error -> {
            val x = d / Timing.SHAKE
            if (x < 1.0) {
                val w = sin(TAU * Timing.SHAKE_HZ * d) * (1.0 - x).pow(2) * smoothstep(d / Timing.SHAKE_EASE_IN)
                out[Key.Hx] = Timing.SHAKE_X * w
                out[Key.Roll] = Timing.SHAKE_ROLL * w
            }
        }
        Expression.Asking -> {
            val x = d / Timing.ALERT
            if (x < 1.0) {
                val dip = if (x < 0.17) smoothstep(x / 0.17) else 1.0 - smoothstep((x - 0.17) / 0.2)
                val up = if (x < 0.17) 0.0 else bump((x - 0.17) / 0.83)
                out[Key.Sy] = -0.05 * dip + 0.07 * up
                out[Key.Sx] = 0.04 * dip - 0.03 * up
                out[Key.Bob] = -1.3 * up
            }
        }
        // A tremble while the eyes settle, then a quick puff.
        Expression.Blocked -> {
            val on = fumeOn(d)
            val pop = Timing.FUME_POP * fumePop(d)
            out[Key.Yaw] = Timing.FUME_YAW * sin(TAU * Timing.FUME_YAW_HZ * d) * on
            out[Key.Roll] = Timing.FUME_ROLL * sin(TAU * Timing.FUME_ROLL_HZ * d) * on
            out[Key.Sx] = pop
            out[Key.Sy] = pop
        }
        else -> {}
    }
    if (sleepy(from) && !sleepy(to)) {
        val q = bump(d / Timing.WAKE)
        out[Key.Sy] += 0.07 * q
        out[Key.Sx] -= 0.03 * q
    }
    return out
}

/** What the act [act] adds to [out] at [d] of its own seconds. */
private fun play(act: Playing, d: Double, out: DoubleArray) {
    val score = act.score
    val side = act.side
    if (score.gaze.isNotEmpty()) {
        var eyesX = 0.0
        var eyesY = 0.0
        var slowX = 0.0
        var headX = 0.0
        var headY = 0.0
        for (look in score.gaze) {
            val x = look.x * (if (score.aside) 0.5 else 1.0) * side
            val y = if (!score.aside) look.y else if (look.x != 0.0) score.height else 0.0
            val u = d - look.at
            if (u >= 0.0) {
                val k = outBack(u / Timing.SACCADE, Timing.SACCADE_S)
                val q = smoothstep((u - act.follow) / Timing.FOLLOW_ACT)
                eyesX = lerp(eyesX, x, k)
                eyesY = lerp(eyesY, y, k)
                headX = lerp(headX, x, q)
                headY = lerp(headY, y, q)
            }
            if (u - act.lag >= 0.0) slowX = lerp(slowX, x, outBack((u - act.lag) / Timing.SACCADE, Timing.SACCADE_S))
        }
        out[Key.Gx] += eyesX
        out[Key.Gy] += eyesY
        out[act.late] += (slowX - eyesX) * 1.6
        out[Key.Yaw] += headX * 0.45
        out[Key.Pitch] += headY * 0.25
        out[Key.Roll] += headX * if (score.aside) 6.0 else 2.0
    }
    fun put(key: Key, v: Double) {
        out[key] += if (key == Key.Roll) v * side else v
    }
    for (e in score.env) {
        val u = d - e.at
        if (u <= 0.0 || u >= e.rise + e.hold + e.fall) continue
        val share = when {
            u < e.rise -> smoothstep(u / e.rise)
            u < e.rise + e.hold -> 1.0
            else -> 1.0 - smoothstep((u - e.rise - e.hold) / e.fall)
        }
        put(e.key, e.v * share)
    }
    for (o in score.osc) {
        val u = d - o.at
        if (u > 0.0 && u < o.len) put(o.key, o.v * sin(TAU * o.hz * u) * (1.0 - u / o.len).pow(2) * smoothstep(u / 0.08))
    }
}

/**
 * What a size changes of a life: the outlines of its eyes and its mouth, tuned for it. What the face
 * does, and when, is the same at every size.
 */
private class Tuned(val detail: Detail, var from: Target, var to: Target, var mouthNow: Mouth)

/** What a face is, over time. */
class Life(seed: Int, state: Expression, head: Head, rgb: DoubleArray, private var size: FaceSize) {
    private val rand = Rng(seed)
    private var detail = detail(size)

    /** The other sizes it is drawn at ([tune]). */
    private val others = HashMap<FaceSize, Tuned>()

    /** What it shows now: the state said, or the reaction that plays over it. */
    var state: Expression = state
        private set
    private var prev = state
    private var from = target(state, detail)
    private var to = from

    /** The mouth as it was last drawn, which a change starts from. */
    private var mouthNow = from.mouth
    private var t0 = -100.0
    private var len = 0.001

    /** Until when the last change moves. */
    private var busyTill = 0.0
    private val blink = Blink(if (expressionDef(state).blink != null) rand.within(0.4, 3.0) else Double.POSITIVE_INFINITY)

    /** Asking's glance, and when it glances next. */
    private var gaze = Gaze(-10.0)
    private var glanceAt = 0.0
    private val acts = Acts()
    internal var playing: Playing? = null
        private set
    private var actAt = Double.POSITIVE_INFINITY
    private var opening: Act? = null

    /** How far and to which side the start of this change goes: never quite the same. */
    private var startSize = 1.0
    private var startSide = 1.0

    /** When the expression began: for an unread message, when it came, which may be before the face was drawn. */
    private var since = 0.0
    private var head = Tween(Shape.of(head), Shape.of(head), Double.NEGATIVE_INFINITY)
    private var headNow = head
    private var colour = Tween(rgb, rgb, Double.NEGATIVE_INFINITY)

    /** The mouth's share, 0 (none) to 1, eased when it is turned on or off. */
    private val mouth = Ease(0.0, Timing.VARIANT)

    /** Done's share of the face, eased in on entering done and out on leaving it, and when done began. */
    private val done = Ease(if (state == Expression.Done) 1.0 else 0.0, Timing.VARIANT)
    private var doneT0 = -100.0
    private val tired = Ease(0.0, Timing.TIRED_IN)

    /** The state said, which a reaction plays over, when it began, and until when the reaction plays. */
    private var said = state
    private var saidSince = 0.0
    private var reactsTill: Double? = null

    init {
        begin(0.0, first = true)
    }

    /**
     * Draws it at [size] from here on: one life is drawn at each size its faces have, one after the
     * other at the same time.
     */
    fun tune(size: FaceSize) {
        if (size == this.size) return
        val next = others.remove(size) ?: detail(size).let { d ->
            val to = target(state, d)
            Tuned(d, Target(from.pose, target(prev, d).eye, target(prev, d).mouth), to, to.mouth)
        }
        others[this.size] = Tuned(detail, from, to, mouthNow)
        this.size = size
        detail = next.detail
        from = next.from
        to = next.to
        mouthNow = next.mouthNow
    }

    /** The expression's life from [t]: its first act and its glances drawn anew. */
    private fun begin(t: Double, first: Boolean) {
        // Long settled: a fresh gaze is at rest where it is.
        gaze = Gaze(t - 10.0)
        glanceAt = t + rand.within(Timing.GLANCE_EVERY)
        playing = null
        acts.changed()
        since = t
        // Asking's start is always the same.
        startSize = 1.0
        startSide = 1.0
        if (state != Expression.Asking) {
            startSize = rand.within(0.75, 1.2)
            startSide = if (rand.next() < 0.5) -1.0 else 1.0
        }
        opening = null
        val life = expressionDef(state).life
        actAt = when {
            life == null -> Double.POSITIVE_INFINITY
            first -> t + rand.within(0.3, life.every[1])
            else -> {
                opening = life.start
                t + len + life.first + rand.within(0.0, if (life.start != null) 0.1 else minOf(1.6, life.every[1] * 0.6))
            }
        }
    }

    /**
     * The state said is [state], since [since] (which only an unread message's face reads). A reaction that
     * plays holds it back, but asking and what stops the bot are shown at once. [jump] (reduced motion) is there
     * at once.
     */
    fun say(state: Expression, since: Double, t: Double, jump: Boolean) {
        val same = state == said
        said = state
        if (state == Expression.Unread && since != saidSince) {
            saidSince = since
            if (this.state == state) this.since = since
        }
        if (same) return
        val atOnce = state == Expression.Asking || state == Expression.Offline || state == Expression.Loading
        if (reactsTill?.let { t < it } == true && !atOnce) return
        reactsTill = null
        set(state, t, jump)
    }

    /** Whether it was said [state] last. */
    fun says(state: Expression): Boolean = said == state

    /**
     * Something of the bot's went well ([Expression.Done]) or wrong ([Expression.Error]): a few seconds of it over
     * its state, never over asking, nor a bot that is off.
     */
    fun react(kind: Expression, t: Double, jump: Boolean) {
        if (said == Expression.Asking || said == Expression.Offline) return
        set(kind, t, jump)
        reactsTill = t + if (kind == Expression.Done) Timing.DONE_PLAYS else Timing.ERROR_PLAYS
    }

    /** A reaction that is over leaves the state it played over. */
    fun settle(t: Double, jump: Boolean) {
        if (reactsTill?.let { t >= it } == true) {
            reactsTill = null
            set(said, t, jump)
        }
    }

    /** Changes to [state] at [t], from what is on screen. */
    private fun set(state: Expression, t: Double, jump: Boolean) {
        if (state == this.state) return
        if (!jump) {
            val now = now(t)
            from = Target(now.pose, now.eye, mouthNow)
            for (other in others.values) {
                other.from = Target(now.pose, mixPoints(other.from.eye, other.to.eye, now.ko), other.mouthNow)
            }
        }
        prev = this.state
        this.state = state
        to = target(state, detail)
        for (other in others.values) other.to = target(state, other.detail)
        t0 = if (jump) -100.0 else t
        len = changeLength(prev, state)
        begin(t, first = false)
        if (state == Expression.Unread) since = saidSince
        blink.next = if (expressionDef(state).blink != null) t + rand.within(0.5, 1.8) else Double.POSITIVE_INFINITY
        val isDone = state == Expression.Done
        if (isDone) doneT0 = if (jump) -100.0 else t
        done.set(if (isDone) 1.0 else 0.0, t, jump)
        // Done's nod outlasts its hop; no other start is as long.
        busyTill = maxOf(busyTill, t + maxOf(len, if (isDone) START else STARTS))
    }

    /** Turns the mouth on or off at `t`: it grows in and fades in, or out; `jump` (reduced motion) is there at once. */
    fun setMouth(on: Boolean, t: Double, jump: Boolean) = mouth.set(if (on) 1.0 else 0.0, t, jump)

    /** Whether its mouth is on already. */
    fun mouthIs(on: Boolean): Boolean = mouth.to == if (on) 1.0 else 0.0

    fun setHead(head: Head, t: Double, jump: Boolean) {
        if (head == headNow) return
        headNow = head
        val now = this.head.from.mix(this.head.to, this.head.share(t))
        this.head = Tween(now, Shape.of(head), if (jump) Double.NEGATIVE_INFINITY else t)
    }

    fun setColour(rgb: DoubleArray, t: Double, jump: Boolean) {
        if (rgb.contentEquals(colour.to)) return
        this.colour = Tween(colourAt(t), rgb, if (jump) Double.NEGATIVE_INFINITY else t)
    }

    private fun colourAt(t: Double): DoubleArray = colour.share(t).let { k -> DoubleArray(3) { lerp(colour.from[it], colour.to[it], k) } }

    /** Whether its head is [head] already. */
    fun headIs(head: Head): Boolean = head == headNow

    /** Whether its colour is [rgb] already. */
    fun colourIs(rgb: DoubleArray): Boolean = rgb.contentEquals(colour.to)

    /** How far the change under way is, 0 to 1. */
    fun progress(t: Double): Double = clamp01((t - t0) / len)

    /** How far the head's last change is, 0 to 1. */
    fun headProgress(t: Double): Double = head.share(t)

    /** Whether anything moves at [t] and needs the next frame: nothing does between two acts, nor while a held part of one holds. */
    fun moving(t: Double): Boolean =
        changing(t) || acting(t) || blink.running(t) || (glances() && t - gaze.t0 < GLANCE) || tired.running(t)

    /** Whether a change moves at [t], which ends, and not only its life, which never does. */
    fun changing(t: Double): Boolean = t < busyTill || head.running(t) || colour.running(t) || mouth.running(t) || done.running(t)

    private fun acting(t: Double): Boolean {
        val act = playing ?: return false
        val d = (t - act.t0) * act.speed
        val moves = act.score.moves
        for (i in moves.indices step 2) if (d >= moves[i] && d <= moves[i + 1]) return true
        return false
    }

    /** When the next event of a face at rest is due (a blink, an act or the next move of one, a glance, the end of a reaction), if it has one. With reduced motion only a reaction ends. */
    fun nextEvent(t: Double, still: Boolean): Double? {
        var next = reactsTill ?: Double.POSITIVE_INFINITY
        if (!still) {
            playing?.let { act ->
                for (i in act.score.moves.indices step 2) {
                    val at = act.t0 + act.score.moves[i] / act.speed
                    if (at > t) next = minOf(next, at)
                }
            }
            if (state == Expression.Unread && since + Timing.TIRED_AFTER > t) next = minOf(next, since + Timing.TIRED_AFTER)
            next = minOf(next, blink.next, actAt)
            if (glances()) next = minOf(next, glanceAt)
        }
        return next.takeIf { it.isFinite() }
    }

    /** It is seen again after a while: its events start again from now, not all at once. */
    fun wake(t: Double) {
        val e = expressionDef(state)
        if (e.life != null && t > actAt) actAt = t + rand.within(0.2, e.life.every[1])
        if (e.blink != null && t > blink.next) blink.next = t + rand.within(0.3, 3.0)
        if (t > glanceAt) glanceAt = t + rand.within(0.5, 6.0)
    }

    /** Whether it glances instead of playing acts: asking, which lives as it always did. */
    private fun glances(): Boolean = state == Expression.Asking

    private fun isTired(t: Double): Boolean = state == Expression.Unread && t - since >= Timing.TIRED_AFTER

    /** Everything the face is at [t] but the blink: what a change starts from. */
    private fun now(t: Double): Now {
        val x = (t - t0) / len
        val ks = smoothstep(x)
        val calm = expressionDef(state).calm
        val kb = if (calm) ks else inOutBack(x, Timing.POSE_C)
        val ko = if (calm) ks else outBack(x, Timing.SHAPE_S)
        val act = idle(t)
        val entry = entryBeat(prev, state, t - t0)
        entry[Key.Bob] *= startSize
        entry[Key.Hx] *= startSize * startSide
        entry[Key.Roll] *= startSize * startSide
        val pose = DoubleArray(POSE_KEYS) { i ->
            lerp(from.pose[i], to.pose[i], if (i < BACK_KEYS) kb else ks) + act[i] * ks + entry[i]
        }
        return Now(pose, mixPoints(from.eye, to.eye, ko), act, ko, ks)
    }

    /** What moves over the resting look at [t], the pose's keys and the mouth's: an act, or asking's glance. */
    private fun idle(t: Double): DoubleArray {
        val out = DoubleArray(KEYS)
        if (glances()) {
            if (t >= glanceAt) {
                val x = rand.within(Timing.GLANCE_AREA[0])
                gaze.retarget(P(x, rand.within(Timing.GLANCE_AREA[1])), t)
                glanceAt = t + rand.within(Timing.GLANCE_EVERY)
            }
            val eyes = gaze.eyes(t)
            val head = gaze.head(t)
            out[Key.Gx] = eyes.x
            out[Key.Gy] = eyes.y
            out[Key.Yaw] = head.x * 0.45
            out[Key.Pitch] = head.y * 0.25
            out[Key.Roll] = head.x * Timing.GLANCE_ROLL
            return out
        }
        val life = expressionDef(state).life ?: return out
        if (t >= actAt) {
            val (act, next) = acts.next(state, life, opening, t - since, t, rand)
            opening = null
            playing = act
            actAt = next
        }
        playing?.let { act ->
            val d = (t - act.t0) * act.speed
            if (d < act.score.len) play(act, d, out)
        }
        return out
    }

    /** The expression's own mouth at [t], with its entry, what its act does to it and the blink's nudge. */
    private fun mouthGoal(t: Double, still: Boolean, gx: Double, lid: Double, act: DoubleArray): Mouth {
        val def = mouthDef(state)
        val d = if (still) 100.0 else t - t0
        var w = def.shape.w
        var curve = def.shape.curve
        var top = def.shape.top
        var bottom = def.shape.bottom
        var wave = def.shape.wave
        var phase = def.shape.phase
        var dx = 0.0
        var size = 1.0
        when (val motion = def.motion) {
            MouthMotion.Still -> {}
            is MouthMotion.Follow -> dx = motion.follow * gx
            is MouthMotion.Pop -> size = lerp(motion.from, 1.0, outBack(d / motion.duration, motion.s))
            is MouthMotion.Wobble -> if (d < Timing.SHAKE) {
                wave += motion.shake * (1.0 - d / Timing.SHAKE).pow(2) * smoothstep(d / Timing.SHAKE_EASE_IN)
                phase = TAU * d / Timing.SHAKE
            }
            is MouthMotion.Clench -> {
                val on = fumeOn(d)
                wave += motion.jitter * on
                phase = TAU * motion.hz * (d - Timing.FUME_TREMBLE_FROM) * on
            }
            MouthMotion.Settle -> {
                val puff = bump((d - DONE.puffAt) / DONE.puffFor)
                w = lerp(w, DONE.puffW, puff)
                top = lerp(top, DONE.puffH, puff)
                bottom = lerp(bottom, DONE.puffH, puff)
                curve *= 1.0 - puff
                w *= 1.0 - DONE.squash * entryBeat(Expression.Done, Expression.Done, d)[Key.Sy]
            }
        }
        val round = clamp01(act[Key.MRound])
        val shape = MouthShape(
            w = lerp(w * (1.0 + act[Key.MWide]), 0.6, round),
            curve = curve * (1.0 - round),
            tilt = def.shape.tilt * (1.0 - round),
            top = lerp(top, 0.5, round) + act[Key.MOpen],
            bottom = lerp(bottom, 0.5, round) + act[Key.MOpen],
            wave = wave * detail.mouthWave,
            freq = def.shape.freq,
            phase = phase + act[Key.MPhase],
        )
        dx += act[Key.MDx]
        val dy = act[Key.MDy] + Timing.MOUTH_BLINK_NUDGE * lid
        val z = detail.mouth
        val squash = 1.0 - Timing.MOUTH_BLINK_SQUASH * lid
        return Mouth(shape.outline().map { P((it.x * size + dx) * z, (it.y * size * squash + dy) * z) }, def.alpha, def.weight * minOf(size, 1.0))
    }

    /** Draws the blink that is due at [t]. Blinks belong to the face, not the state: a change never cuts one. */
    private fun blinkAt(t: Double) {
        val e = expressionDef(state)
        if (e.blink == null || t < blink.next) return
        blink.start = t
        blink.lag = if (e.life != null) rand.within(0.0, Timing.BLINK_LAG) else 0.0
        blink.late = if (rand.next() < 0.5) 0 else 1
        blink.double = rand.next() < e.blink.double
        val next = lerp(e.blink.between[0], e.blink.between[1], rand.next().pow(Timing.BLINK_INTERVAL_BIAS))
        blink.next = t + next * if (isTired(t)) 3.0 else 1.0
    }

    /** The face at `t`. `still` draws the expression at rest (reduced motion: no blink, no act). */
    fun draw(t: Double, still: Boolean): Drawing = build(sketch(t, still))

    /**
     * What the face is at `t`, cheaply: the numbers its drawing is built from. The life moves on
     * (blinks and acts drawn) as it is asked.
     */
    fun sketch(t: Double, still: Boolean): Sketch {
        val now = if (still) Now(to.pose.copyOf(), to.eye, DoubleArray(KEYS), 1.0, 1.0) else now(t)
        val pose = now.pose.copyOf()
        // Tired: the whole face sinks and stays down, the lids half closed.
        tired.set(if (!still && isTired(t)) 1.0 else 0.0, t, still)
        val low = tired.value(t)
        if (low > 1e-4) {
            pose[Key.Bob] += 1.3 * low
            pose[Key.Sy] -= 0.06 * low
            pose[Key.Sx] += 0.02 * low
            pose[Key.Roll] += 3.0 * low
            pose[Key.Pitch] += 0.3 * low
            pose[Key.Lid] += 0.38 * low
        }
        // Done's face: the head nods, the lower lids rise into a squint.
        val done = if (still) done.to else done.value(t)
        if (done > 1e-4) {
            val d = if (still) 100.0 else t - doneT0
            val nod = done * bump((d - DONE.nodAt) / DONE.nodFor)
            pose[Key.Pitch] += DONE.nodPitch * nod
            pose[Key.Bob] += DONE.nodBob * nod
            pose[Key.Squint] += done * DONE.squint * smoothstep((d - DONE.squintAt) / DONE.squintIn)
        }
        val squint = pose[Key.Squint]
        val eye = if (squint > 1e-4) {
            now.eye.map { P(it.x, it.y - minOf(squint, 1.0) * maxOf(0.0, it.y - (SQUINT[0] + SQUINT[1] * it.x * it.x))) }
        } else {
            now.eye
        }
        if (!still) blinkAt(t)
        val left = if (still) 0.0 else blink.lid(0, t)
        val right = if (still) 0.0 else blink.lid(1, t)
        // The mouth follows the first eye's lid.
        val goal = mouthGoal(t, still, pose[Key.Gx].coerceIn(-1.0, 1.0), if (blink.late == 0) right else left, now.act)
        mouthNow = if (still) {
            goal
        } else {
            Mouth(
                mixPoints(from.mouth.points, goal.points, now.ko),
                lerp(from.mouth.alpha, goal.alpha, now.ks),
                lerp(from.mouth.weight, goal.weight, now.ks),
            )
        }
        val share = if (still) mouth.to else mouth.value(t)
        val shape = if (still || !head.running(t)) head.to else head.from.mix(head.to, head.share(t))
        val rgb = if (still || !colour.running(t)) colour.to else colourAt(t)
        return Sketch(pose, eye, left, right, shape, rgb, if (share > 0.0) mouthNow to share else null)
    }

    /** The drawing of [sketch]: the outlines, smoothed and stroked, which costs. */
    fun build(sketch: Sketch): Drawing {
        val q = sketch.pose
        val shape = sketch.shape
        val d = detail
        val grey = clamp01(q[Key.Grey])
        val rgb = DoubleArray(3) { lerp(sketch.rgb[it], NEUTRAL[it], grey) }
        val lids = doubleArrayOf(clamp01(q[Key.Lid] + sketch.left), clamp01(q[Key.Lid] + sketch.right))

        val yaw = (q[Key.Yaw] * d.gain).coerceIn(-1.0, 1.0)
        val pitch = (q[Key.Pitch] * d.gain).coerceIn(-1.0, 1.0)
        val gx = q[Key.Gx].coerceIn(-1.0, 1.0)
        val gy = q[Key.Gy].coerceIn(-1.0, 1.0)
        val share = sketch.mouth?.second ?: 0.0

        // The eyes sit round the head: turned aside, one comes nearer the middle, the other goes round it, narrower.
        val turned = yaw * TURN
        val reach = shape.spread * d.spread / sin(EYE_ANGLE)
        fun stroke(lid: Double) = lerp(q[Key.Weight], CLOSED_WEIGHT, lid) * d.weight
        val widest = stroke(maxOf(lids[0], lids[1]))
        val round = Eye.Round.outline(1.0)
        val half = 0.5 * (sketch.eye.maxOf { it.x } - sketch.eye.minOf { it.x })
        val size = (1.0 + q[Key.Grow]) * d.eye
        val centres = arrayOf(AHEAD, AHEAD)
        val narrow = DoubleArray(2)
        val eyes = List(2) { slot ->
            val side = if (slot == 0) -1.0 else 1.0
            val angle = side * EYE_ANGLE + turned
            val thin = maxOf(cos(angle) / cos(EYE_ANGLE), 0.3)
            narrow[slot] = thin
            val cx = 16.0 + sin(angle) * reach + gx * 1.6 + q[if (slot == 0) Key.LagL else Key.LagR]
            val cy = shape.eyesY - Timing.MOUTH_EYES_UP * share + pitch * 1.6 + gy * 1.3 + q[Key.Drop] + q[if (slot == 0) Key.EyL else Key.EyR]
            // A lid that lifts: this eye goes towards the open one.
            val open = mixPoints(sketch.eye, round, clamp01(q[if (slot == 0) Key.OpL else Key.OpR]))
            val lo = open.minOf { it.y * size }
            val hi = open.maxOf { it.y * size }
            val mid = lo + 0.62 * (hi - lo)
            val lid = lids[slot]
            val outline = open.map { P(cx + it.x * side * size * thin, cy + mid + (it.y * size - mid) * (1.0 - lid)) }
            // Nor over the top of a low head, when an eye hops.
            val sink = maxOf(0.0, shape.topAt(cx.coerceIn(8.0, 24.0)) + 0.5 + widest / 2.0 - outline.minOf { it.y })
            centres[slot] = P(cx, cy + sink + mid * lid)
            if (sink > 0.0) outline.map { P(it.x, it.y + sink) } else outline
        }
        // Whatever the head and the gaze, the eyes stay inside the outline: both slide back by what would leave it.
        var over = 0.0
        for (eye in eyes) for (p in eye) {
            val by = abs(p.x - 16.0) - (shape.halfAt(p.y) - widest / 2.0 - 0.3)
            if (by > abs(over)) over = by * sign(p.x - 16.0)
        }

        val inked = ArrayList<List<P>>(2)
        val glints = ArrayList<Triple<List<P>, Double, Int>>(4)
        for (slot in 0..1) {
            val lid = lids[slot]
            val outline = smooth(if (over == 0.0) eyes[slot] else eyes[slot].map { P(it.x - over, it.y) })
            inked.add(grow(outline, maxOf(stroke(lid), 0.1)))

            // The glints: up and right on the round eye, sliding a little against the gaze, smaller as the lids close,
            // fitted to what the lids leave of the eye ([fitGlint]). Never a sliver cut by a lid.
            val whole = half * size
            val rx = whole * narrow[slot]
            val ry = whole * 1.03 * (1.0 - lid)
            val amount = clamp01(q[Key.Glint])
            val open = (1.0 - lid).pow(Glint.LID_POWER)
            val show = if (d.glint > 0.0) Glint.OPACITY * amount * clamp01(open * 3.0) else 0.0
            val r = rx * Glint.RADIUS * lerp(Glint.DIM_SIZE, 1.0, amount) * maxOf(q[Key.Glint], 1.0) * d.glint * open
            if (show <= 0.0 || r <= 0.0) continue
            fun put(at: DoubleArray, r: Double, share: Double) {
                val from = P(
                    centres[slot].x - over + rx * (at[0] - gx * Glint.FOLLOW),
                    centres[slot].y + ry * (at[1] - gy * Glint.FOLLOW),
                )
                val (c, radius, shown) = fitGlint(outline, from, r, rx * Glint.FIT_MARGIN)
                glints.add(Triple(circle(c, radius), show * share * shown, slot))
            }
            put(Glint.AT, r, 1.0)
            if (d.glint2) put(Glint.SECOND_AT, r * Glint.SECOND_RADIUS, Glint.SECOND_OPACITY)
        }

        // The mouth: inside the head's transform, so it turns, tilts, bobs and squashes with it; it grows in with its share.
        var mouth = emptyList<P>()
        var mouthAlpha = 0.0
        sketch.mouth?.let { (m, share) ->
            if (clamp01(share * m.alpha) <= 0.001) return@let
            val grown = lerp(Timing.MOUTH_GROW_FROM, 1.0, share)
            val mx = 16.0 + sin(turned) * shape.spread * 1.15 + gx * 0.6
            val my = shape.mouthY + pitch * 2.2
            val thin = maxOf(cos(turned), 0.6)
            mouth = grow(smooth(m.points.map { P(mx + it.x * grown * thin, my + it.y * grown) }), maxOf(m.weight * grown, 0.1) * d.weight)
            mouthAlpha = clamp01(share * m.alpha)
        }

        return Drawing(
            head = smooth(shape.points),
            rgb = rgb,
            alpha = clamp01(q[Key.Alpha]),
            eyes = inked,
            glints = glints,
            mouth = mouth,
            mouthAlpha = mouthAlpha,
            blink = maxOf(sketch.left, sketch.right),
            translate = P(q[Key.Hx] + yaw * 0.9, q[Key.Bob] + pitch * 0.6),
            roll = q[Key.Roll] * d.gain,
            scale = P(q[Key.Sx], q[Key.Sy]),
            base = shape.base,
        )
    }
}
