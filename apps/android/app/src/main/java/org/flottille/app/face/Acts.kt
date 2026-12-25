package org.flottille.app.face

import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.pow

/*
 * What a face does between two moments of rest: its acts, as the window's (`flottille-face`'s `acts.rs`), which are the
 * prototype's (`docs/research/face.html`). An act is a short score that starts and ends at nothing, so that
 * between two of them a face draws no frame. It has several ways to be played, and each time its numbers are
 * drawn again. The next act is drawn by weight, never the last one again nor two in turn, a rare one now and
 * then. Everything comes from the face's one generator, in the window's own order: the same seed gives the same
 * acts (`FaceFixtureTest`).
 */

/** A number of a pose, or of a mouth over its expression's: those of the head first, then the eyes', then the mouth's. */
internal enum class Key {
    Yaw, Pitch, Roll, Gx, Gy, Bob, Hx, Sx, Sy, Drop,
    Lid, Alpha, Grey, Weight, Glint, Squint, EyL, EyR, OpL, OpR, Grow, LagL, LagR,
    MOpen, MWide, MRound, MDx, MDy, MPhase,
}

/** How many keys move on the pose's curve, how many a pose has, and how many there are. */
internal const val BACK_KEYS = 10
internal const val POSE_KEYS = 23
internal const val KEYS = 29

/** The eyes jump there at [at], the head follows. */
internal class LookAt(val at: Double, val x: Double, val y: Double)

/** A value that goes up, holds and comes back. */
internal class Env(val key: Key, val at: Double, val rise: Double, val hold: Double, val fall: Double, val v: Double)

/** A tremble that dies out. */
internal class Osc(val key: Key, val at: Double, val len: Double, val hz: Double, val v: Double)

/** The score of an act. */
internal class Score(
    /** Its glance is to the side, half as far, at a [height] drawn each time. */
    val aside: Boolean = false,
    /** It may be played to the other side. */
    val mirror: Boolean = false,
    val height: Double = 0.0,
    val gaze: List<LookAt> = emptyList(),
    val env: List<Env> = emptyList(),
    val osc: List<Osc> = emptyList(),
) {
    /** When it really moves, from and to, two by two: a glance that holds draws nothing. */
    val moves: DoubleArray = DoubleArray(gaze.size * 2 + env.size * 4 + osc.size * 2).also { out ->
        var n = 0
        for (g in gaze) {
            out[n++] = g.at
            out[n++] = g.at + Timing.GLANCE_MOVES + Timing.FOLLOW_ACT
        }
        for (e in env) {
            out[n++] = e.at
            out[n++] = e.at + e.rise
            out[n++] = e.at + e.rise + e.hold
            out[n++] = e.at + e.rise + e.hold + e.fall
        }
        for (o in osc) {
            out[n++] = o.at
            out[n++] = o.at + o.len
        }
    }
    val len: Double = run {
        var most = 0.0
        for (i in 1 until moves.size step 2) most = maxOf(most, moves[i])
        most + 0.05
    }

    /** The same act, never the same numbers. */
    fun varied(r: Rng): Score {
        fun far() = r.within(0.75, 1.25)
        val head = r.within(0.0, 0.07)
        val dx = far()
        val dy = far()
        // The last look back comes sooner or later, and what comes after it with it.
        val hold = if (gaze.size > 1) r.within(-0.12, 0.7) else 0.0
        val cut = if (gaze.size > 1) gaze.last().at - 0.02 else Double.POSITIVE_INFINITY
        fun late(at: Double) = if (at >= cut) at + hold else at
        val height = r.within(-0.4, 0.35)
        return Score(
            aside,
            mirror,
            height,
            gaze.map { LookAt(late(it.at), it.x * dx, it.y * dy) },
            env.map { e ->
                if (e.key == Key.MPhase) return@map Env(e.key, late(e.at), e.rise, e.hold, e.fall, e.v)
                val spans = e.at < cut && e.at + e.rise <= cut && e.at + e.rise + e.hold >= cut
                val lag = if (e.key == Key.Roll || e.key == Key.Yaw || e.key == Key.Hx || e.key == Key.Pitch) head else 0.0
                // What is full stays full: a lid that closes, a round mouth.
                val full = abs(e.v) >= 0.95 && (e.key == Key.Lid || e.key == Key.MRound || e.key == Key.OpL || e.key == Key.OpR)
                val v = if (full) e.v else e.v * far()
                Env(e.key, late(e.at) + lag, e.rise, if (spans) e.hold + hold else e.hold, e.fall, v)
            },
            osc.map { o ->
                val len = o.len * far()
                val hz = o.hz * far()
                Osc(o.key, o.at + head, len, hz, o.v * far())
            },
        )
    }
}

/** The acts: at rest, dozing, busy, waiting, unread, then done's, error's and blocked's, then loading's. [ways] is how many ways one has, none for one written on the spot; a [rare] one comes about one time in twelve. */
internal enum class Act(val ways: Int, val rare: Boolean = false) {
    Aside(3), SlowBlink(3), Hum(3), Breath(3), LookUp(2), Yawn(2, true), Sneeze(2, true),
    SleepBreath(2), DeepBreath(2), Shift(2), Snort(2, true),
    Phrase(0), Rush(0), Grumble(0), List(0), Exclaim(0), Hm2(3), Nono(3), Aha(2, true),
    GoesBy(3), Zips(2), PassesOver(2), FollowsNod(3), GlanceBack(3),
    Sway(0), Swing(0), TapTap(3), HuffWell(3), LeanGrow(3), HopHop(3), YouAwayYou(3), Peek(2, true), BigSigh(3),
    Joy(3), Nod(2), Ohno(3), Tremble(2), Sigh(2), LookDown(2), Huff(3), Sulk(2),
    Wave(2), WaveBack(2), Swap(3), Juggle(2),
}

/** An act and its weight. */
internal class Weighed(val act: Act, val weight: Double)

/** An act being played: [way] from 0, [side] 1 or -1, [follow] how long after the eyes the head follows, [lag] how late the eye [late] is. */
internal class Playing(
    val act: Act,
    val way: Int,
    val score: Score,
    val t0: Double,
    val speed: Double,
    val side: Double,
    val follow: Double,
    val lag: Double,
    val late: Key,
)

/** How far the impatient one is in his crescendo. */
private class Round(val at: Double, val rise: Double, val peak: Double)

/** What a face remembers of its acts: the last eight since its expression changed, how each was played last, and the crescendo of an unread message. */
internal class Acts {
    private val past = ArrayList<Act>()
    private val lastWay = IntArray(Act.entries.size) { -1 }
    private var round: Round? = null
    private var eager = 0.0

    /** The expression changed: what was played before it counts no more. */
    fun changed() {
        past.clear()
        round = null
    }

    /** The next act at [t], [since] seconds after the expression began, and when the one after it comes. [opening] takes the place of the act drawn. */
    fun next(expression: Expression, def: ActDef, opening: Act?, since: Double, t: Double, r: Rng): Pair<Playing, Double> {
        val unread = expression == Expression.Unread
        val drawn = if (unread) impatient(since, r) else draw(def.acts, r)
        val act = opening ?: drawn
        val (score, way) = play(act, r)
        val speed = r.within(0.82, 1.22)
        val side = if (score.mirror && r.next() < 0.5) -1.0 else 1.0
        val follow = r.within(0.04, 0.16)
        val lag = r.within(0.012, 0.05)
        val late = if (r.next() < 0.5) Key.LagL else Key.LagR
        val rest = if (unread && since >= Timing.TIRED_AFTER) r.within(8.0, 18.0) else pause(def.every[0], def.every[1], r)
        return Playing(act, way, score, t, speed, side, follow, lag, late) to t + score.len / speed + rest
    }

    /** The act drawn among [acts] by weight. */
    private fun draw(acts: List<Weighed>, r: Rng): Act {
        val n = past.size
        fun back(k: Int) = past.getOrNull(n - k)
        val rare = acts.filter { it.act.rare && it.act !in past }
        var can = if (rare.isNotEmpty() && r.next() < 0.085) rare else acts.filter { !it.act.rare }
        can = can.filter { it.act != back(1) && !(n > 2 && it.act == back(2) && back(1) == back(3)) }
        if (can.isEmpty()) can = acts
        var pick = r.next() * can.sumOf { it.weight }
        for (one in can) {
            pick -= one.weight
            if (pick < 0.0) return one.act
        }
        return can.last().act
    }

    /** The impatient one's next act, by how far he is in his crescendo, that ends on a sigh and starts again. Tired, he only sighs. */
    private fun impatient(since: Double, r: Rng): Act {
        if (since >= Timing.TIRED_AFTER) return Act.BigSigh
        val now = round?.takeIf { since >= it.at } ?: Round(since, r.within(10.0, 21.0), r.within(5.0, 9.0))
        round = now
        val into = since - now.at
        val k = smoothstep(into / now.rise)
        eager = k
        if (into > now.rise + now.peak) {
            round = null
            return Act.BigSigh
        }
        fun w(act: Act, calm: Double, mid: Double, top: Double) =
            Weighed(act, if (k < 0.5) lerp(calm, mid, k * 2.0) else lerp(mid, top, k * 2.0 - 1.0))
        return draw(
            listOf(
                w(Act.Sway, 6.0, 2.4, 0.8),
                w(Act.Swing, 2.5, 4.0, 5.0),
                w(Act.TapTap, 1.5, 2.0, 2.0),
                w(Act.HuffWell, 0.3, 2.2, 1.6),
                w(Act.LeanGrow, 0.2, 2.0, 2.2),
                w(Act.HopHop, 0.0, 0.8, 3.0),
                w(Act.YouAwayYou, 1.2, 0.8, 0.2),
                w(Act.Peek, 0.2, 0.5, 0.5),
            ),
            r,
        )
    }

    /** The score of [act], another way than last time (with two ways only, not always, or they would take turns), and which way. */
    private fun play(act: Act, r: Rng): Pair<Score, Int> {
        past.add(act)
        if (past.size > 8) past.removeAt(0)
        if (act.ways == 0) return written(act, r) to 0
        var last = lastWay[act.ordinal]
        if (last >= 0 && act.ways == 2 && r.next() < 0.5) last = -1
        var way = floor(r.next() * (if (last < 0) act.ways else act.ways - 1)).toInt()
        if (last in 0..way) way += 1
        lastWay[act.ordinal] = way
        return score(act, way, r).varied(r) to way
    }

    /** The score of an act written on the spot. */
    private fun written(act: Act, r: Rng): Score =
        when (act) {
            Act.Rush -> phrase(r, least = 9.0, most = 13.0, open = 0.75, nods = 0.1, slow = 0.72)
            Act.List -> phrase(r, least = 3.0, most = 4.0, nods = 1.0, slow = 1.7)
            Act.Grumble -> phrase(r, open = 0.6, nods = 0.05, slow = 0.95, low = true)
            Act.Exclaim -> phrase(r, least = 2.0, most = 3.0, open = 1.12, nods = 0.8, slow = 1.35, lifted = true)
            Act.Sway -> {
                val n = count(r, 1.0, 4.0)
                val beat = r.within(0.5, 0.75)
                val roll = r.within(2.5, 5.0)
                swings(n, beat, roll, r.within(0.4, 0.9), 0.0, r)
            }
            Act.Swing -> {
                val n = count(r, 2.0, 6.0)
                val beat = lerp(0.4, 0.26, eager) * r.within(0.85, 1.2)
                val roll = lerp(9.0, 14.0, eager) * r.within(0.75, 1.1)
                swings(n, beat, roll, lerp(1.2, 2.0, eager), 0.5 + 0.5 * eager, r)
            }
            else -> phrase(r)
        }
}

/** A pause between two acts: mostly a short one, now and then a long one. */
private fun pause(a: Double, b: Double, r: Rng): Double =
    if (r.next() < 0.12) r.within(b * 1.3, b * 2.4 + 0.4) else lerp(a, b, r.next().pow(1.4))

private val SAID = arrayOf(-0.52 to 1.0, -0.3 to 1.0, -0.3 to 1.0, 0.06 to 0.6)

/**
 * A phrase of the one who talks to himself: syllables of uneven length and opening, each round ("o"), flat ("e") or
 * plain ("a"), the eyes going along the line, a nod on some, then a breath in.
 */
private fun phrase(
    r: Rng,
    least: Double = 5.0,
    most: Double = 9.0,
    open: Double = 1.0,
    nods: Double = 0.35,
    slow: Double = 1.0,
    low: Boolean = false,
    lifted: Boolean = false,
): Score {
    val pace = slow * r.within(0.85, 1.2)
    val n = floor(r.within(least, most) + 0.5).toInt()
    val env = ArrayList<Env>()
    val gaze = ArrayList<LookAt>()
    var at = 0.02
    var x = -0.62
    val reach = 1.24 / maxOf(1.0, n - 1.0)
    for (i in 0 until n) {
        val long = i == n - 1 || r.next() < 0.25
        val hold = if (long) r.within(0.07, 0.14) else r.within(0.01, 0.04)
        val (wide, less) = SAID[(r.next() * 4.0).toInt()]
        val v = r.within(0.75 * open, 1.2 * open) * less
        val up = 0.055 * minOf(1.2, pace)
        val down = 0.075 * minOf(1.3, pace)
        env.add(Env(Key.MOpen, at, up, hold, down, v))
        env.add(Env(Key.MWide, at, up, hold, down, wide))
        if (r.next() < nods) {
            env.add(Env(Key.Pitch, at, 0.08, 0.02, 0.16, 0.26))
            env.add(Env(Key.Bob, at, 0.08, 0.02, 0.16, 0.75))
        }
        gaze.add(LookAt(at, x, -0.05))
        x += reach * r.within(0.7, 1.15)
        at += (0.13 + hold + (if (r.next() < 0.2) 0.1 else r.within(0.0, 0.03))) * pace
    }
    if (low) {
        env.add(Env(Key.Lid, 0.0, 0.15, at, 0.2, 0.18))
        env.add(Env(Key.Pitch, 0.0, 0.2, at, 0.25, 0.25))
    }
    if (lifted) {
        env.add(Env(Key.OpL, 0.0, 0.1, at * 0.8, 0.2, 1.0))
        env.add(Env(Key.OpR, 0.05, 0.1, at * 0.7, 0.2, 0.8))
        env.add(Env(Key.Pitch, 0.0, 0.12, at * 0.8, 0.2, -0.35))
    }
    if (r.next() < 0.4) env.add(Env(if (r.next() < 0.5) Key.OpL else Key.OpR, at * 0.4, 0.1, 0.25, 0.18, 0.7))
    env.add(Env(Key.Roll, 0.0, at * 0.45, 0.0, at * 0.5, r.within(-4.0, 4.0)))
    // He does not always read from the left.
    val read = if (r.next() < 0.3) gaze.map { LookAt(it.at, -it.x, it.y) } else gaze
    env.add(Env(Key.Sy, at, 0.16, 0.02, 0.2, 0.03))
    env.add(Env(Key.MRound, at, 0.12, 0.04, 0.16, 0.5))
    return Score(gaze = read + LookAt(at + 0.04, 0.0, 0.0), env = env)
}

/** Swings from one foot to the other: the head goes on at the end of each, and hangs there. */
private fun swings(n: Double, beat: Double, roll: Double, hx: Double, loll: Double, r: Rng): Score {
    val env = ArrayList<Env>()
    var side = if (r.next() < 0.5) 1.0 else -1.0
    for (i in 0 until n.toInt()) {
        val at = i * beat
        val k = r.within(0.85, 1.1)
        env.add(Env(Key.Roll, at, beat * 0.8, 0.02, beat * 0.9, roll * side * k))
        env.add(Env(Key.Hx, at, beat * 0.75, 0.02, beat * 0.9, hx * side * k))
        env.add(Env(Key.Yaw, at + beat * 0.25, beat * 0.8, 0.02, beat * 0.8, -0.3 * loll * side))
        env.add(Env(Key.Bob, at + beat * 0.5, beat * 0.35, 0.0, beat * 0.4, 0.9 * loll))
        if (loll > 0.0) {
            env.add(Env(Key.Roll, at + beat * 0.6, beat * 0.3, 0.0, beat * 0.45, 4.0 * loll * side))
            env.add(Env(Key.Gx, at + beat * 0.2, beat * 0.7, 0.0, beat * 0.8, -0.28 * loll * side))
        }
        side = -side
    }
    return Score(env = env)
}

/** A whole number from [a] to [b]. */
private fun count(r: Rng, a: Double, b: Double): Double = a + floor(r.next() * (b - a + 1.0))

private inline fun times(n: Double, f: (Double) -> List<Env>): List<Env> = (0 until n.toInt()).flatMap { f(it.toDouble()) }

/** A hop of height [v]. */
private fun hop(at: Double, v: Double): List<Env> = listOf(
    Env(Key.Sy, at, 0.07, 0.0, 0.08, -0.08),
    Env(Key.Bob, at + 0.09, 0.14, 0.02, 0.15, -v),
    Env(Key.Sy, at + 0.39, 0.06, 0.0, 0.14, -0.07),
)

/** Both lids lift, one less and later than the other. */
private fun lids(r: Rng, at: Double, rise: Double, hold: Double, fall: Double, v: Double): List<Env> =
    listOf(Key.OpL, Key.OpR).map { key ->
        val from = at + r.within(0.0, 0.09)
        Env(key, from, rise, hold, fall, v * r.within(0.5, 1.0))
    }

/** The score of each way of an act, as the window writes it (`acts.rs`, `score`): a table, a row of numbers a line. */
private fun score(act: Act, way: Int, r: Rng): Score =
    when (act to way) {
        Act.Aside to 0 -> Score(aside = true, mirror = true, gaze = listOf(LookAt(0.0, 1.0, 1.0),
            LookAt(1.5, 0.0, 0.0)))
        Act.Aside to 1 -> Score(aside = true, mirror = true, gaze = listOf(LookAt(0.0, 0.8, 1.0),
            LookAt(r.within(0.6, 1.0), -0.7, 1.0), LookAt(r.within(1.6, 2.3), 0.0, 0.0)))
        Act.Aside to 2 -> Score(aside = true, mirror = true, gaze = listOf(LookAt(0.0, 1.0, 1.0),
            LookAt(0.5, 1.35, 1.2), LookAt(r.within(1.3, 2.6), 0.0, 0.0)),
            env = listOf(Env(Key.MWide, 0.4, 0.2, 0.5, 0.3, -0.3)))
        Act.SlowBlink to 0 -> Score(env = listOf(Env(Key.Lid, 0.0, 0.2, 0.16, 0.34, 1.0),
            Env(Key.Squint, 0.0, 0.2, 0.3, 0.38, 0.5)))
        Act.SlowBlink to 1 -> Score(env = listOf(Env(Key.Lid, 0.0, 0.2, 0.1, 0.25, 1.0),
            Env(Key.Lid, 0.75, 0.16, 0.06, 0.3, 1.0)))
        Act.SlowBlink to 2 -> Score(env = listOf(Env(Key.Lid, 0.0, 0.35, 0.55, 0.45, 1.0),
            Env(Key.Sy, 0.1, 0.5, 0.2, 0.6, 0.025), Env(Key.Squint, 0.6, 0.3, 0.3, 0.4, 0.5)))
        Act.Hum to 0 -> Score(mirror = true, env = listOf(Env(Key.Roll, 0.0, 0.34, 0.12, 0.34, 4.5),
            Env(Key.Roll, 0.86, 0.34, 0.12, 0.4, -4.5), Env(Key.MOpen, 0.1, 0.14, 0.2, 0.16, 0.34),
            Env(Key.MOpen, 0.95, 0.14, 0.24, 0.2, 0.34), Env(Key.MWide, 0.1, 0.14, 1.0, 0.2, -0.3),
            Env(Key.Squint, 0.0, 0.3, 1.2, 0.35, 0.35)))
        Act.Hum to 1 -> { val n = count(r, 3.0, 5.0); val b = r.within(0.32, 0.46);
            Score(mirror = true, env = times(n) { i -> listOf(Env(Key.Roll, i * b, b * 0.8, 0.03, b * 0.9,
            if (i % 2.0 != 0.0) -4.0 else 4.0), Env(Key.MOpen, i * b + 0.05, 0.1, 0.06, 0.12, r.within(0.18,
            0.42))) } + listOf(Env(Key.MRound, 0.0, 0.15, n * b, 0.2, 0.7))) }
        Act.Hum to 2 -> Score(mirror = true, env = listOf(Env(Key.Yaw, 0.0, 0.5, 0.3, 0.6, 0.35),
            Env(Key.Roll, 0.0, 0.5, 0.3, 0.6, 5.0)) + times(count(r, 2.0, 4.0)) {
            i -> listOf(Env(Key.MOpen, 0.2 + i * 0.27, 0.08, 0.05, 0.1, r.within(0.2, 0.45))) })
        Act.Breath to 0 -> Score(env = listOf(Env(Key.Sy, 0.0, 0.8, 0.1, 0.9, 0.045),
            Env(Key.Sx, 0.0, 0.8, 0.1, 0.9, -0.018), Env(Key.Bob, 0.0, 0.8, 0.1, 0.9, -0.4),
            Env(Key.MRound, 1.0, 0.25, 0.2, 0.5, 0.55)))
        Act.Breath to 1 -> Score(env = listOf(Env(Key.Sy, 0.0, 0.5, 0.05, 0.5, 0.03),
            Env(Key.Bob, 0.0, 0.5, 0.05, 0.5, -0.3), Env(Key.MRound, 0.55, 0.12, 0.15, 0.25, 0.7)))
        Act.Breath to 2 -> Score(env = listOf(Env(Key.Sy, 0.0, 1.1, 0.35, 0.8, 0.055),
            Env(Key.Bob, 0.0, 1.1, 0.35, 0.8, -0.5), Env(Key.Lid, 0.7, 0.4, 0.4, 0.5, 0.45),
            Env(Key.MRound, 1.4, 0.2, 0.3, 0.5, 0.8)))
        Act.LookUp to 0 -> Score(mirror = true, gaze = listOf(LookAt(0.0, 0.3, -1.0), LookAt(1.5, 0.0, 0.0)),
            env = listOf(Env(Key.MRound, 0.4, 0.2, 0.6, 0.3, 0.6)))
        Act.LookUp to 1 -> Score(mirror = true, gaze = listOf(LookAt(0.0, -0.4, -0.8), LookAt(0.5, 0.0, -1.0),
            LookAt(0.95, 0.45, -0.75), LookAt(r.within(1.5, 2.2), 0.0, 0.0)))
        Act.Yawn to 0 -> Score(env = listOf(Env(Key.MRound, 0.0, 0.4, 0.9, 0.35, 1.0),
            Env(Key.MOpen, 0.15, 0.5, 0.6, 0.35, 1.15), Env(Key.Lid, 0.3, 0.4, 0.7, 0.4, 0.85),
            Env(Key.Pitch, 0.0, 0.6, 0.5, 0.5, -0.6), Env(Key.Sy, 0.0, 0.7, 0.4, 0.5, 0.06),
            Env(Key.Lid, 2.0, 0.12, 0.05, 0.2, 1.0)))
        Act.Yawn to 1 -> Score(mirror = true, env = listOf(Env(Key.MRound, 0.0, 0.5, 1.2, 0.4, 1.0),
            Env(Key.MOpen, 0.2, 0.6, 0.8, 0.4, 0.95), Env(Key.Lid, 0.2, 0.5, 1.0, 0.4, 0.95),
            Env(Key.Roll, 0.1, 0.7, 0.7, 0.6, 9.0), Env(Key.Sy, 0.0, 0.8, 0.6, 0.5, 0.07)))
        Act.Sneeze to 0 -> Score(env = listOf(Env(Key.Pitch, 0.0, 0.55, 0.12, 0.08, -0.7),
            Env(Key.Sy, 0.0, 0.55, 0.12, 0.08, 0.06), Env(Key.Lid, 0.15, 0.4, 0.4, 0.3, 0.9),
            Env(Key.MRound, 0.0, 0.4, 0.3, 0.06, 1.0), Env(Key.MOpen, 0.1, 0.4, 0.2, 0.06, 0.5),
            Env(Key.Bob, 0.72, 0.06, 0.05, 0.3, 2.2), Env(Key.Pitch, 0.72, 0.06, 0.05, 0.35, 0.8),
            Env(Key.MOpen, 0.74, 0.05, 0.05, 0.15, 0.7)), osc = listOf(Osc(Key.Roll, 1.05, 0.5, 5.0, 5.0)))
        Act.Sneeze to 1 -> Score(env = listOf(Env(Key.Pitch, 0.0, 0.3, 0.05, 0.1, -0.45),
            Env(Key.Pitch, 0.5, 0.4, 0.1, 0.08, -0.75), Env(Key.Lid, 0.1, 0.25, 0.1, 0.2, 0.6),
            Env(Key.Lid, 0.55, 0.3, 0.45, 0.3, 0.95), Env(Key.MRound, 0.0, 0.3, 0.8, 0.06, 0.9),
            Env(Key.Bob, 1.08, 0.06, 0.05, 0.32, 2.4), Env(Key.MOpen, 1.08, 0.05, 0.07, 0.16, 0.8)),
            osc = listOf(Osc(Key.Hx, 1.4, 0.5, 5.0, 1.2)))
        Act.SleepBreath to 0 -> Score(env = listOf(Env(Key.Sy, 0.0, 1.9, 0.1, 2.3, 0.05),
            Env(Key.Sx, 0.0, 1.9, 0.1, 2.3, -0.022), Env(Key.Bob, 0.0, 1.9, 0.1, 2.3, -0.5),
            Env(Key.MOpen, 0.0, 1.9, 0.1, 2.3, 0.4)))
        Act.SleepBreath to 1 -> Score(env = listOf(Env(Key.Sy, 0.0, 1.5, 0.3, 1.9, 0.04),
            Env(Key.Bob, 0.0, 1.5, 0.3, 1.9, -0.4), Env(Key.MOpen, 0.2, 1.4, 0.3, 1.6, 0.3),
            Env(Key.MWide, 1.9, 0.4, 0.2, 0.6, -0.3)))
        Act.DeepBreath to 0 -> Score(env = listOf(Env(Key.Sy, 0.0, 2.3, 0.5, 2.6, 0.075),
            Env(Key.Sx, 0.0, 2.3, 0.5, 2.6, -0.03), Env(Key.Bob, 0.0, 2.3, 0.5, 2.6, -0.8),
            Env(Key.MOpen, 0.3, 2.0, 0.4, 2.2, 0.65)))
        Act.DeepBreath to 1 -> Score(env = times(2.0) { i -> listOf(Env(Key.Sy, i * 2.1, 0.9, 0.05, 1.1, 0.045),
            Env(Key.Bob, i * 2.1, 0.9, 0.05, 1.1, -0.45),
            Env(Key.MOpen, i * 2.1, 0.9, 0.05, 1.1, r.within(0.25, 0.55))) })
        Act.Shift to 0 -> Score(env = listOf(Env(Key.Roll, 0.0, 1.0, 2.6, 1.2, -8.0),
            Env(Key.Sy, 0.2, 0.6, 0.0, 0.8, 0.03)))
        Act.Shift to 1 -> Score(env = listOf(Env(Key.Roll, 0.0, 0.9, 1.4, 1.0, 6.0),
            Env(Key.Pitch, 0.0, 0.9, 1.4, 1.0, 0.3), Env(Key.MWide, 0.5, 0.2, 0.3, 0.3, 0.3)))
        Act.Snort to 0 -> Score(env = listOf(Env(Key.Pitch, 0.0, 1.3, 0.0, 0.09, 0.8),
            Env(Key.Bob, 0.0, 1.3, 0.0, 0.09, 1.3), Env(Key.Bob, 1.36, 0.08, 0.0, 0.3, -1.0),
            Env(Key.OpL, 1.4, 0.1, 0.5, 0.7, 0.55), Env(Key.OpR, 1.46, 0.1, 0.35, 0.7, 0.5),
            Env(Key.MOpen, 1.36, 0.06, 0.1, 0.3, 0.5)))
        Act.Snort to 1 -> Score(mirror = true, env = listOf(Env(Key.Roll, 0.0, 1.6, 0.0, 0.12, 11.0),
            Env(Key.Roll, 1.75, 0.2, 0.1, 0.5, -3.0), Env(Key.OpR, 1.7, 0.12, 0.6, 0.8, 0.6),
            Env(Key.MWide, 1.7, 0.1, 0.3, 0.4, -0.3)))
        Act.Hm2 to 0 -> Score(mirror = true, gaze = listOf(LookAt(0.0, 0.42, -1.35), LookAt(0.95, 0.0, 0.0)),
            env = listOf(Env(Key.OpR, 0.0, 0.12, 0.8, 0.2, 1.0), Env(Key.OpL, 0.05, 0.14, 0.7, 0.2, 0.45),
            Env(Key.Roll, 0.0, 0.25, 0.6, 0.3, -5.0), Env(Key.MRound, 0.1, 0.12, 0.4, 0.18, 1.0),
            Env(Key.MOpen, 0.18, 0.12, 0.16, 0.18, 0.3)))
        Act.Hm2 to 1 -> Score(mirror = true, gaze = listOf(LookAt(0.0, -0.55, -1.2), LookAt(0.55, 0.5, -1.3),
            LookAt(r.within(1.1, 1.6), 0.0, 0.0)), env = lids(r, 0.0, 0.12, 0.95, 0.2, 1.0) + listOf(Env(Key.MRound,
            0.6, 0.12, 0.35, 0.18, 1.0), Env(Key.MOpen, 0.65, 0.1, 0.2, 0.18, 0.35)))
        Act.Hm2 to 2 -> Score(mirror = true, gaze = listOf(LookAt(0.0, 0.75, -0.6), LookAt(1.25, 0.0, 0.0)),
            env = listOf(Env(Key.OpR, 0.0, 0.12, 1.0, 0.2, 1.0), Env(Key.Lid, 0.35, 0.15, 0.5, 0.2, 0.2),
            Env(Key.Roll, 0.0, 0.3, 0.8, 0.3, 7.0), Env(Key.MWide, 0.1, 0.15, 0.9, 0.2, -0.45),
            Env(Key.MDx, 0.2, 0.15, 0.7, 0.2, 0.9)))
        Act.Nono to 0 -> Score(osc = listOf(Osc(Key.Hx, 0.05, 1.0, 2.6, 0.7)),
            env = listOf(Env(Key.Yaw, 0.0, 0.14, 0.0, 0.16, -0.5), Env(Key.Yaw, 0.2, 0.15, 0.0, 0.17, 0.55),
            Env(Key.Yaw, 0.42, 0.15, 0.0, 0.17, -0.5), Env(Key.Yaw, 0.64, 0.15, 0.0, 0.22, 0.32),
            Env(Key.MOpen, 0.05, 0.07, 0.05, 0.1, 0.75), Env(Key.MWide, 0.05, 0.07, 0.05, 0.1, -0.4),
            Env(Key.MOpen, 0.46, 0.07, 0.06, 0.12, 0.85), Env(Key.MWide, 0.46, 0.07, 0.06, 0.12, -0.45),
            Env(Key.Lid, 0.0, 0.12, 0.75, 0.2, 0.28)))
        Act.Nono to 1 -> { val n = count(r, 2.0, 5.0); val b = r.within(0.17, 0.25);
            Score(mirror = true, env = times(n) { i -> listOf(Env(Key.Yaw, i * b, b * 0.7, 0.0, b * 0.8,
            (if (i % 2.0 != 0.0) 0.5 else -0.5) * (1.0 - i / (n + 2.0)))) } + listOf(Env(Key.MOpen, 0.05, 0.07, 0.05,
            0.1, 0.7), Env(Key.MWide, 0.05, 0.07, 0.05, 0.1, -0.4), Env(Key.Lid, 0.0, 0.12, n * b, 0.2, 0.3))) }
        Act.Nono to 2 -> Score(env = listOf(Env(Key.Roll, 0.0, 0.18, 0.0, 0.2, -5.0),
            Env(Key.Roll, 0.28, 0.18, 0.0, 0.2, 5.0), Env(Key.Roll, 0.56, 0.18, 0.0, 0.25, -3.0),
            Env(Key.MWide, 0.0, 0.1, 0.7, 0.2, 0.25), Env(Key.Lid, 0.0, 0.1, 0.8, 0.2, 0.4)))
        Act.Aha to 0 -> Score(env = lids(r, 0.0, 0.08, 0.7, 0.25, 1.0) + listOf(Env(Key.Grow, 0.0, 0.1, 0.6, 0.25,
            0.12)) + hop(0.02, 1.8) + listOf(Env(Key.MRound, 0.05, 0.08, 0.3, 0.15, 1.0),
            Env(Key.MOpen, 0.05, 0.08, 0.25, 0.15, 0.6), Env(Key.Pitch, 0.75, 0.1, 0.0, 0.2, 0.35),
            Env(Key.Pitch, 1.05, 0.1, 0.0, 0.25, 0.3)))
        Act.Aha to 1 -> Score(mirror = true, gaze = listOf(LookAt(0.0, 0.3, -1.4), LookAt(0.7, 0.0, 0.0)),
            env = lids(r, 0.0, 0.1, 0.55, 0.2, 1.0) + listOf(Env(Key.Roll, 0.0, 0.12, 0.45, 0.25, 8.0),
            Env(Key.MOpen, 0.1, 0.07, 0.25, 0.12, 0.85)))
        Act.GoesBy to 0 -> Score(env = listOf(Env(Key.Gx, 0.0, 0.8, 0.7, 0.8, 1.32),
            Env(Key.Yaw, 0.1, 0.85, 0.6, 0.85, 0.7), Env(Key.Roll, 0.1, 0.85, 0.6, 0.85, 3.5),
            Env(Key.MRound, 0.75, 0.2, 0.3, 0.25, 0.7)))
        Act.GoesBy to 1 -> { val h = r.within(0.1, 1.2); Score(env = listOf(Env(Key.Gx, 0.0, 1.15, h, 0.75, 1.32),
            Env(Key.Yaw, 0.12, 1.15, h, 0.75, 0.72), Env(Key.Gy, 0.2, 0.5, h, 0.7, -0.35),
            Env(Key.Pitch, 0.6, 0.3, 0.1, 0.4, 0.25))) }
        Act.GoesBy to 2 -> Score(env = listOf(Env(Key.Gx, 0.0, 0.45, 0.3, 0.1, 0.6),
            Env(Key.Gx, 0.7, 0.55, r.within(0.3, 0.9), 0.7, 1.3), Env(Key.Yaw, 0.1, 0.6, 0.2, 0.3, 0.3),
            Env(Key.Yaw, 0.75, 0.6, 0.5, 0.75, 0.7), Env(Key.MRound, 1.2, 0.15, 0.3, 0.25, 0.8)))
        Act.Zips to 0 -> Score(gaze = listOf(LookAt(0.0, 1.3, 0.0), LookAt(r.within(0.8, 1.6), 0.0, 0.0)),
            env = listOf(Env(Key.Yaw, 0.06, 0.3, 0.5, 0.5, 0.4), Env(Key.Grow, 0.0, 0.1, 0.4, 0.3, 0.08),
            Env(Key.MOpen, 0.08, 0.08, 0.15, 0.2, 0.4)))
        Act.Zips to 1 -> Score(gaze = listOf(LookAt(0.0, 1.3, 0.1), LookAt(0.45, 0.1, 0.0), LookAt(0.9, 1.3, -0.1),
            LookAt(1.7, 0.0, 0.0)))
        Act.PassesOver to 0 -> Score(env = listOf(Env(Key.Gx, 0.0, 0.7, 0.0, 0.7, 0.8),
            Env(Key.Gy, 0.0, 0.7, 0.0, 0.7, -1.0), Env(Key.Gx, 0.7, 0.7, 0.4, 0.8, 0.55),
            Env(Key.Pitch, 0.1, 0.7, 0.0, 0.7, -0.5), Env(Key.Yaw, 0.1, 1.2, 0.4, 0.9, 0.65),
            Env(Key.Roll, 0.1, 0.9, 0.2, 0.9, 5.0)))
        Act.PassesOver to 1 -> Score(env = listOf(Env(Key.Gx, 0.0, 1.0, 0.3, 0.9, 1.3),
            Env(Key.Gy, 0.1, 0.5, 0.0, 0.5, 0.75), Env(Key.Yaw, 0.1, 1.05, 0.2, 0.9, 0.7),
            Env(Key.MRound, 1.0, 0.2, 0.2, 0.3, 0.7)))
        Act.FollowsNod to 0 -> Score(env = listOf(Env(Key.Bob, 0.0, 0.2, 0.0, 0.26, 0.8),
            Env(Key.Pitch, 0.0, 0.2, 0.0, 0.26, 0.4), Env(Key.Bob, 0.55, 0.2, 0.0, 0.3, 0.6),
            Env(Key.Pitch, 0.55, 0.2, 0.0, 0.3, 0.3)))
        Act.FollowsNod to 1 -> Score(env = times(count(r, 1.0, 4.0)) {
            i -> listOf(Env(Key.Bob, i * 0.36, 0.14, 0.0, 0.2, 0.7),
            Env(Key.Pitch, i * 0.36, 0.14, 0.0, 0.2, r.within(0.2, 0.45))) })
        Act.FollowsNod to 2 -> Score(mirror = true, env = listOf(Env(Key.Roll, 0.0, 0.35, 0.8, 0.4, 7.0),
            Env(Key.Pitch, 0.4, 0.16, 0.0, 0.25, 0.35), Env(Key.MWide, 0.2, 0.2, 0.7, 0.3, 0.25)))
        Act.GlanceBack to 0 -> Score(gaze = listOf(LookAt(0.0, 0.62, -0.1), LookAt(1.1, 0.0, 0.0)))
        Act.GlanceBack to 1 -> Score(gaze = listOf(LookAt(0.0, 0.65, -0.15), LookAt(r.within(0.5, 1.6), 0.0, 0.0)),
            env = listOf(Env(Key.OpL, 0.05, 0.12, 0.4, 0.2, 0.8), Env(Key.Pitch, 0.35, 0.12, 0.0, 0.2, 0.3)))
        Act.GlanceBack to 2 -> Score(gaze = listOf(LookAt(0.0, 0.65, 0.5), LookAt(0.8, 0.65, -0.2),
            LookAt(1.6, 0.0, 0.0)))
        Act.YouAwayYou to 0 -> Score(mirror = true, gaze = listOf(LookAt(0.0, 0.75, 0.55), LookAt(0.95, 0.0, 0.0)),
            env = listOf(Env(Key.Bob, 1.05, 0.14, 0.0, 0.18, -0.9), Env(Key.Squint, 1.0, 0.2, 0.5, 0.4, 0.3)))
        Act.YouAwayYou to 1 -> Score(mirror = true, gaze = listOf(LookAt(0.0, -0.8, 0.2), LookAt(0.7, 0.8, 0.3),
            LookAt(r.within(1.3, 1.9), 0.0, 0.0)), env = listOf(Env(Key.MWide, 0.2, 0.2, 0.9, 0.3, -0.3)))
        Act.YouAwayYou to 2 -> Score(mirror = true, gaze = listOf(LookAt(0.0, 0.35, -0.7), LookAt(1.2, 0.0, 0.0)),
            env = listOf(Env(Key.MRound, 0.2, 0.2, 0.6, 0.2, 0.9)) + hop(1.25, r.within(0.7, 1.5)))
        Act.Peek to 0 -> Score(env = listOf(Env(Key.Bob, 0.0, 0.5, 0.7, 0.12, 5.0),
            Env(Key.Sy, 0.0, 0.5, 0.7, 0.12, -0.12), Env(Key.Bob, 1.32, 0.1, 0.02, 0.2, -2.4),
            Env(Key.Grow, 1.3, 0.1, 0.5, 0.3, 0.15), Env(Key.Squint, 0.2, 0.3, 0.7, 0.1, 0.5)))
        Act.Peek to 1 -> Score(mirror = true, env = listOf(Env(Key.Hx, 0.0, 0.5, 0.6, 0.2, 2.4),
            Env(Key.Roll, 0.0, 0.5, 0.6, 0.2, 15.0), Env(Key.Grow, 0.4, 0.3, 0.3, 0.3, 0.12),
            Env(Key.MRound, 0.4, 0.2, 0.3, 0.2, 0.8)))
        Act.TapTap to 0 -> Score(env = listOf(Env(Key.Bob, 0.0, 0.07, 0.0, 0.08, -1.5),
            Env(Key.Sy, 0.14, 0.04, 0.0, 0.06, -0.07), Env(Key.Bob, 0.22, 0.07, 0.0, 0.09, -1.7),
            Env(Key.Sy, 0.38, 0.05, 0.0, 0.15, -0.08), Env(Key.Pitch, 0.36, 0.08, 0.0, 0.16, 0.3)))
        Act.TapTap to 1 -> { val b = r.within(0.19, 0.25); Score(env = times(count(r, 3.0, 5.0)) {
            i -> listOf(Env(Key.Bob, i * b, 0.07, 0.0, 0.09, -r.within(0.9, 1.7)),
            Env(Key.Sy, i * b + 0.13, 0.04, 0.0, 0.06, -0.06)) }) }
        Act.TapTap to 2 -> Score(mirror = true, env = times(count(r, 2.0, 4.0)) {
            i -> listOf(Env(Key.Roll, i * 0.23, 0.08, 0.0, 0.12, if (i % 2.0 != 0.0) -6.0 else 6.0),
            Env(Key.Bob, i * 0.23, 0.08, 0.0, 0.1, -1.2)) })
        Act.HopHop to 0 -> Score(mirror = true, env = listOf(Env(Key.Sy, 0.0, 0.08, 0.0, 0.08, -0.1),
            Env(Key.Bob, 0.09, 0.14, 0.02, 0.15, -3.0), Env(Key.Sy, 0.4, 0.05, 0.0, 0.09, -0.11),
            Env(Key.Bob, 0.49, 0.13, 0.02, 0.15, -2.7), Env(Key.Sy, 0.79, 0.06, 0.0, 0.2, -0.1),
            Env(Key.Roll, 0.09, 0.16, 0.05, 0.2, 7.0), Env(Key.Roll, 0.5, 0.16, 0.05, 0.24, -7.0),
            Env(Key.MWide, 0.05, 0.1, 0.7, 0.2, -0.25)))
        Act.HopHop to 1 -> Score(mirror = true, env = hop(0.0, 3.0) + hop(0.44, 2.2) + hop(0.86,
            1.4) + listOf(Env(Key.Hx, 0.0, 0.4, 0.2, 0.6, 1.8)))
        Act.HopHop to 2 -> Score(mirror = true, env = hop(0.0, 1.6) + hop(0.46, 3.2) + listOf(Env(Key.Yaw, 0.5, 0.14,
            0.05, 0.25, 0.6), Env(Key.Roll, 0.5, 0.14, 0.05, 0.25, -8.0)))
        Act.LeanGrow to 0 -> Score(env = listOf(Env(Key.Sx, 0.0, 0.3, 0.75, 0.22, 0.09),
            Env(Key.Sy, 0.0, 0.3, 0.75, 0.22, 0.1), Env(Key.Pitch, 0.0, 0.3, 0.75, 0.22, 0.35),
            Env(Key.Grow, 0.1, 0.55, 0.45, 0.2, 0.17), Env(Key.MWide, 0.1, 0.2, 0.75, 0.2, -0.35),
            Env(Key.Bob, 1.3, 0.07, 0.0, 0.12, -0.9)))
        Act.LeanGrow to 1 -> Score(mirror = true, env = listOf(Env(Key.Sx, 0.0, 0.25, 0.2, 0.15, 0.06),
            Env(Key.Sy, 0.0, 0.25, 0.2, 0.15, 0.07), Env(Key.Grow, 0.0, 0.25, 0.2, 0.15, 0.1),
            Env(Key.Sx, 0.65, 0.2, 0.7, 0.2, 0.09), Env(Key.Sy, 0.65, 0.2, 0.7, 0.2, 0.1),
            Env(Key.Grow, 0.65, 0.2, 0.7, 0.2, 0.17), Env(Key.Roll, 0.65, 0.2, 0.7, 0.2, 8.0)))
        Act.LeanGrow to 2 -> Score(env = listOf(Env(Key.Sx, 0.0, 0.7, 0.5, 0.15, 0.1),
            Env(Key.Sy, 0.0, 0.7, 0.5, 0.15, 0.1), Env(Key.Pitch, 0.0, 0.7, 0.5, 0.15, 0.4),
            Env(Key.Grow, 0.2, 0.7, 0.3, 0.2, 0.17), Env(Key.OpL, 0.2, 0.3, 0.8, 0.2, 1.0)),
            osc = listOf(Osc(Key.Hx, 0.75, 0.5, 7.0, 0.7)))
        Act.HuffWell to 0 -> Score(mirror = true, gaze = listOf(LookAt(0.0, 0.55, -1.3), LookAt(1.75, 0.0, 0.0)),
            env = listOf(Env(Key.Roll, 0.0, 0.3, 1.2, 0.2, 7.0), Env(Key.Sx, 0.25, 0.4, 0.35, 0.12, 0.09),
            Env(Key.MWide, 0.25, 0.3, 0.45, 0.1, -0.5), Env(Key.MOpen, 1.12, 0.09, 0.22, 0.2, 0.42),
            Env(Key.MWide, 1.12, 0.09, 0.22, 0.2, -0.5), Env(Key.Sy, 1.1, 0.14, 0.15, 0.3, -0.06),
            Env(Key.Bob, 1.75, 0.1, 0.02, 0.15, -2.4), Env(Key.Sy, 2.02, 0.06, 0.0, 0.18, -0.07),
            Env(Key.Grow, 1.75, 0.12, 0.5, 0.3, 0.18), Env(Key.Roll, 1.85, 0.16, 0.45, 0.3, -9.0),
            Env(Key.MOpen, 1.95, 0.08, 0.05, 0.12, 0.6)))
        Act.HuffWell to 1 -> Score(mirror = true, gaze = listOf(LookAt(0.0, -0.7, -1.1), LookAt(0.55, 0.6, -1.25),
            LookAt(1.6, 0.0, 0.0)), env = listOf(Env(Key.Sx, 0.4, 0.4, 0.3, 0.12, 0.08),
            Env(Key.MWide, 0.4, 0.3, 0.4, 0.12, -0.5),
            Env(Key.MOpen, 1.15, 0.09, 0.15, 0.2, 0.45)) + hop(1.6, 2.0) + listOf(Env(Key.Roll, 1.65, 0.16, 0.5, 0.35,
            r.within(6.0, 11.0))))
        Act.HuffWell to 2 -> Score(mirror = true, gaze = listOf(LookAt(0.0, 0.9, 0.3), LookAt(1.5, 0.0, 0.0)),
            env = listOf(Env(Key.Roll, 0.0, 0.35, 0.9, 0.18, 10.0), Env(Key.Lid, 0.1, 0.3, 0.8, 0.12, 0.35),
            Env(Key.MRound, 0.3, 0.2, 0.6, 0.15, 0.9), Env(Key.Grow, 1.5, 0.1, 0.5, 0.3, 0.17),
            Env(Key.OpL, 1.5, 0.08, 0.5, 0.3, 1.0), Env(Key.MOpen, 1.6, 0.08, 0.06, 0.12, r.within(0.4, 0.7))))
        Act.BigSigh to 0 -> Score(env = listOf(Env(Key.Sy, 0.0, 0.45, 0.05, 0.3, 0.05),
            Env(Key.Sy, 0.65, 0.45, 0.3, 0.9, -0.07), Env(Key.Bob, 0.6, 0.5, 0.3, 0.9, 1.4),
            Env(Key.Pitch, 0.6, 0.5, 0.3, 0.9, 0.35), Env(Key.Lid, 0.55, 0.35, 0.5, 0.8, 0.5),
            Env(Key.MRound, 0.6, 0.15, 0.4, 0.4, 0.9)))
        Act.BigSigh to 1 -> Score(mirror = true, env = listOf(Env(Key.Roll, 0.2, 0.7, 0.6, 0.9, 9.0),
            Env(Key.Bob, 0.3, 0.6, 0.5, 0.9, 1.6), Env(Key.Sy, 0.3, 0.6, 0.5, 0.9, -0.06),
            Env(Key.MRound, 0.3, 0.2, 0.6, 0.4, 0.8), Env(Key.Lid, 0.2, 0.4, 0.8, 0.7, 0.45)))
        Act.BigSigh to 2 -> Score(env = listOf(Env(Key.Sy, 0.0, 0.7, 0.1, 0.4, 0.06),
            Env(Key.Lid, 0.5, 0.4, 0.9, 0.6, 0.9), Env(Key.Sy, 1.0, 0.5, 0.4, 0.8, -0.05),
            Env(Key.Bob, 1.0, 0.5, 0.4, 0.8, 1.3), Env(Key.MOpen, 1.0, 0.2, 0.3, 0.4, 0.4),
            Env(Key.MWide, 1.0, 0.2, 0.3, 0.4, -0.4)))
        Act.Joy to 0 -> Score(mirror = true, env = listOf(Env(Key.Sy, 0.0, 0.08, 0.0, 0.08, -0.08),
            Env(Key.Bob, 0.09, 0.15, 0.02, 0.16, -2.2), Env(Key.Sy, 0.42, 0.06, 0.0, 0.14, -0.07),
            Env(Key.Roll, 0.05, 0.2, 0.05, 0.22, 8.0), Env(Key.Roll, 0.48, 0.22, 0.05, 0.24, -7.0),
            Env(Key.Roll, 0.95, 0.2, 0.05, 0.3, 4.0), Env(Key.MOpen, 0.05, 0.1, 0.3, 0.2, 0.55),
            Env(Key.Squint, 0.0, 0.2, 1.1, 0.35, 0.3)))
        Act.Joy to 1 -> Score(env = listOf(Env(Key.Pitch, 0.1, 0.2, 0.05, 0.3, 0.45),
            Env(Key.Bob, 0.1, 0.2, 0.05, 0.3, 0.9), Env(Key.Pitch, 0.75, 0.18, 0.02, 0.35, 0.3),
            Env(Key.Bob, 0.75, 0.18, 0.02, 0.35, 0.6), Env(Key.Squint, 0.0, 0.25, 1.4, 0.4, 0.35),
            Env(Key.Sy, 1.35, 0.35, 0.1, 0.5, r.within(0.03, 0.05)), Env(Key.MRound, 1.6, 0.15, 0.15, 0.35, 0.6)))
        Act.Joy to 2 -> { val n = count(r, 4.0, 6.0); val b = r.within(0.24, 0.31);
            Score(mirror = true, env = times(n) { i -> listOf(Env(Key.Roll, i * b, b * 0.8, 0.0, b * 0.9,
            (if (i % 2.0 != 0.0) -9.0 else 9.0) * (1.0 - i / (n + 3.0))),
            Env(Key.Hx, i * b, b * 0.8, 0.0, b * 0.9, (if (i % 2.0 != 0.0) -1.3 else 1.3) * (1.0 - i / (n + 3.0))),
            Env(Key.Bob, i * b + b * 0.4, b * 0.4, 0.0, b * 0.4, -1.0)) } + listOf(Env(Key.MOpen, 0.05, 0.1, 0.45, 0.2,
            0.5), Env(Key.Squint, 0.0, 0.2, n * b, 0.4, 0.3))) }
        Act.Nod to 0 -> Score(env = listOf(Env(Key.Pitch, 0.0, 0.26, 0.04, 0.4, 0.34),
            Env(Key.Bob, 0.0, 0.26, 0.04, 0.4, 0.6), Env(Key.Squint, 0.0, 0.3, 0.1, 0.45, 0.25)))
        Act.Nod to 1 -> Score(env = times(count(r, 2.0, 3.0)) {
            i -> listOf(Env(Key.Pitch, i * 0.34, 0.12, 0.0, 0.18, 0.28),
            Env(Key.Bob, i * 0.34, 0.12, 0.0, 0.18, 0.5)) })
        Act.Ohno to 0 -> Score(osc = listOf(Osc(Key.Hx, 0.55, 1.1, 3.0, 1.7), Osc(Key.Roll, 0.55, 1.1, 3.0, 7.0)),
            env = listOf(Env(Key.MRound, 0.0, 0.1, 0.35, 0.2, 1.0), Env(Key.MOpen, 0.0, 0.1, 0.35, 0.2, 0.75),
            Env(Key.OpL, 0.0, 0.08, 0.35, 0.25, 1.0), Env(Key.OpR, 0.0, 0.08, 0.35, 0.25, 1.0),
            Env(Key.Bob, 0.55, 0.4, 0.6, 0.7, 1.0), Env(Key.Sy, 0.55, 0.4, 0.6, 0.7, -0.05),
            Env(Key.MPhase, 0.6, 1.5, 0.0, 0.0, 12.56637)))
        Act.Ohno to 1 -> Score(env = listOf(Env(Key.OpL, 0.0, 0.08, 0.7, 0.5, 1.0),
            Env(Key.OpR, 0.05, 0.08, 0.6, 0.5, 1.0), Env(Key.MRound, 0.0, 0.1, 0.5, 0.4, 1.0),
            Env(Key.MOpen, 0.0, 0.1, 0.3, 0.5, 0.8), Env(Key.Bob, 0.5, 1.0, 0.5, 0.7, 2.0),
            Env(Key.Sy, 0.5, 1.0, 0.5, 0.7, -0.09), Env(Key.Sx, 0.5, 1.0, 0.5, 0.7, 0.03),
            Env(Key.Pitch, 0.5, 1.0, 0.5, 0.7, 0.4), Env(Key.MPhase, 0.8, 1.6, 0.0, 0.0, 12.56637)))
        Act.Ohno to 2 -> Score(mirror = true, gaze = listOf(LookAt(0.0, -0.8, 0.0), LookAt(0.34, 0.8, 0.0),
            LookAt(0.68, -0.7, 0.1), LookAt(1.05, 0.0, 0.0)), env = listOf(Env(Key.OpL, 0.0, 0.08, 0.95, 0.3, 1.0),
            Env(Key.OpR, 0.04, 0.08, 0.9, 0.3, 1.0), Env(Key.MWide, 0.0, 0.1, 0.9, 0.3, 0.12),
            Env(Key.MPhase, 0.0, 1.2, 0.0, 0.0, 12.56637), Env(Key.Bob, 1.1, 0.4, 0.4, 0.6, 1.2)),
            osc = listOf(Osc(Key.Roll, 1.1, 0.8, 4.0, 7.0)))
        Act.Tremble to 0 -> Score(osc = listOf(Osc(Key.Hx, 0.0, 0.55, 5.5, 0.7), Osc(Key.Roll, 0.0, 0.55, 5.5, 2.0)),
            env = listOf(Env(Key.MPhase, 0.0, 0.7, 0.0, 0.0, 6.28318)))
        Act.Tremble to 1 -> Score(osc = listOf(Osc(Key.Roll, 0.0, 0.8, 4.0, 3.0)),
            env = listOf(Env(Key.Lid, 0.0, 0.2, 0.4, 0.3, 0.3), Env(Key.MPhase, 0.0, 0.9, 0.0, 0.0, 6.28318)))
        Act.Sigh to 0 -> Score(env = listOf(Env(Key.Bob, 0.0, 0.6, 0.1, 0.9, 0.8),
            Env(Key.Sy, 0.0, 0.6, 0.1, 0.9, -0.04), Env(Key.Lid, 0.0, 0.5, 0.3, 0.7, 0.3),
            Env(Key.MWide, 0.0, 0.6, 0.1, 0.9, -0.2)))
        Act.Sigh to 1 -> Score(mirror = true, env = listOf(Env(Key.Yaw, 0.0, 0.5, 0.6, 0.7, 0.35),
            Env(Key.Pitch, 0.0, 0.5, 0.6, 0.7, 0.4), Env(Key.Bob, 0.0, 0.5, 0.6, 0.7, 0.8),
            Env(Key.MWide, 0.3, 0.3, 0.4, 0.5, -0.25)))
        Act.LookDown to 0 -> Score(mirror = true, gaze = listOf(LookAt(0.0, 0.4, 0.8), LookAt(1.6, 0.0, 0.0)))
        Act.LookDown to 1 -> Score(mirror = true, gaze = listOf(LookAt(0.0, 0.6, 0.3), LookAt(0.8, -0.5, 0.6),
            LookAt(1.8, 0.0, 0.0)), env = listOf(Env(Key.MWide, 0.4, 0.3, 0.6, 0.4, -0.2)))
        Act.Huff to 0 -> Score(osc = listOf(Osc(Key.Yaw, 0.0, 0.5, 12.0, 0.05), Osc(Key.Roll, 0.0, 0.5, 9.0, 1.4)),
            env = listOf(Env(Key.Sx, 0.5, 0.07, 0.0, 0.2, 0.045), Env(Key.Sy, 0.5, 0.07, 0.0, 0.2, 0.045),
            Env(Key.MWide, 0.46, 0.08, 0.0, 0.24, -0.35)))
        Act.Huff to 1 -> Score(env = listOf(Env(Key.Sx, 0.0, 0.35, 0.25, 0.12, 0.06),
            Env(Key.Sy, 0.0, 0.35, 0.25, 0.12, 0.03), Env(Key.MWide, 0.0, 0.3, 0.3, 0.1, -0.45),
            Env(Key.MOpen, 0.62, 0.07, 0.1, 0.2, 0.35), Env(Key.Sy, 0.62, 0.12, 0.05, 0.35, -0.05)))
        Act.Huff to 2 -> Score(mirror = true, env = listOf(Env(Key.Roll, 0.0, 0.12, 0.05, 0.2, 5.0),
            Env(Key.Roll, 0.35, 0.12, 0.05, 0.3, -4.0), Env(Key.Lid, 0.0, 0.12, 0.6, 0.3, 0.2)))
        Act.Sulk to 0 -> Score(mirror = true, gaze = listOf(LookAt(0.0, 0.8, 0.1), LookAt(2.0, 0.0, 0.0)),
            env = listOf(Env(Key.MDx, 0.2, 0.3, 1.2, 0.4, -0.7)))
        Act.Sulk to 1 -> Score(mirror = true, gaze = listOf(LookAt(0.0, 0.5, -0.8), LookAt(1.3, 0.0, 0.0)),
            env = listOf(Env(Key.Lid, 0.2, 0.3, 0.6, 0.3, 0.25), Env(Key.MWide, 0.2, 0.2, 0.7, 0.3, -0.3)))
        Act.Wave to 0 -> Score(env = listOf(Env(Key.EyL, 0.0, 0.24, 0.0, 0.28, -2.0),
            Env(Key.EyR, 0.2, 0.24, 0.0, 0.28, -2.0), Env(Key.MDy, 0.38, 0.22, 0.0, 0.26, -0.9)))
        Act.Wave to 1 -> Score(env = listOf(Env(Key.EyL, 0.0, 0.2, 0.05, 0.22, -2.4),
            Env(Key.EyR, 0.14, 0.2, 0.05, 0.22, -2.4), Env(Key.MDy, 0.28, 0.2, 0.0, 0.25, -1.0),
            Env(Key.Sy, 0.0, 0.3, 0.0, 0.35, 0.025)))
        Act.WaveBack to 0 -> Score(env = listOf(Env(Key.EyR, 0.0, 0.24, 0.0, 0.28, -1.7),
            Env(Key.EyL, 0.2, 0.24, 0.0, 0.28, -2.2), Env(Key.MDy, 0.38, 0.22, 0.0, 0.26, -0.9)))
        Act.WaveBack to 1 -> Score(env = listOf(Env(Key.EyR, 0.0, 0.3, 0.0, 0.3, 1.5),
            Env(Key.EyL, 0.2, 0.3, 0.0, 0.3, 1.2), Env(Key.MDy, 0.4, 0.25, 0.0, 0.3, 0.6)))
        Act.Swap to 0 -> Score(env = listOf(Env(Key.EyL, 0.0, 0.2, r.within(0.3, 1.0), 0.25, -1.3),
            Env(Key.EyR, 0.04, 0.2, r.within(0.3, 1.0), 0.25, 1.3), Env(Key.Roll, 0.0, 0.3, 0.4, 0.3, 4.0)))
        Act.Swap to 1 -> Score(env = listOf(Env(Key.EyR, 0.0, 0.25, 0.3, 0.3, -1.6),
            Env(Key.MDy, 0.1, 0.25, 0.2, 0.3, -0.6), Env(Key.Lid, r.within(0.3, 0.6), 0.1, 0.03, 0.18, 1.0)))
        Act.Swap to 2 -> Score(mirror = true, gaze = listOf(LookAt(0.0, 0.7, 0.0), LookAt(0.5, -0.7, 0.0),
            LookAt(1.0, 0.0, 0.0)), env = listOf(Env(Key.EyL, 0.0, 0.2, 0.0, 0.25, -1.4),
            Env(Key.EyR, 0.5, 0.2, 0.0, 0.25, -1.4)))
        Act.Juggle to 0 -> { val b = r.within(0.26, 0.36); Score(env = times(count(r, 2.0, 3.0)) {
            i -> listOf(Env(Key.EyL, i * b * 2.0, b * 0.9, 0.0, b, -2.0),
            Env(Key.EyR, i * b * 2.0 + b, b * 0.9, 0.0, b, -1.8)) } + listOf(Env(Key.MRound, 0.0, 0.2, b * 3.0, 0.3,
            0.5))) }
        Act.Juggle to 1 -> Score(env = listOf(Env(Key.EyL, 0.0, 0.18, 0.02, 0.2, -1.8),
            Env(Key.EyR, 0.03, 0.18, 0.02, 0.2, -1.8)) + hop(0.0, 0.9) + listOf(Env(Key.MOpen, 0.1, 0.1, 0.1, 0.15,
            0.25)))
        else -> error("$act has no way $way")
    }
