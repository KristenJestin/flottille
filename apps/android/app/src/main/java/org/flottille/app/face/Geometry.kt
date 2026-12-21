package org.flottille.app.face

import kotlin.math.PI
import kotlin.math.atan2
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.sin

/*
 * Outlines as polygons, as the window's (`face/geometry.rs`): the smooth curve through an
 * outline, a stroke with round joins as the outline grown by half its width, a glint fitted to
 * what the lids leave of its eye, and clipping (the loading's shimmer cut to the head).
 */

/** The segments each quadratic piece of a smooth outline is flattened into. */
internal const val STEPS = 4

/** The closed curve through the midpoints of an outline, each point being the control of a quadratic piece, flattened. */
internal fun smooth(points: List<P>): List<P> {
    val n = points.size
    fun mid(a: P, b: P) = P((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)
    val out = ArrayList<P>(n * STEPS)
    var from = mid(points[n - 1], points[0])
    for (i in 0 until n) {
        val control = points[i]
        val to = mid(control, points[(i + 1) % n])
        for (step in 1..STEPS) {
            val t = step.toDouble() / STEPS
            val u = 1.0 - t
            out.add(
                P(
                    u * u * from.x + 2.0 * u * t * control.x + t * t * to.x,
                    u * u * from.y + 2.0 * u * t * control.y + t * t * to.y,
                ),
            )
        }
        from = to
    }
    return out
}

/** Twice the signed area: positive when the polygon runs clockwise on screen (y down). */
private fun area2(points: List<P>): Double {
    val n = points.size
    var sum = 0.0
    for (i in 0 until n) {
        val a = points[i]
        val b = points[(i + 1) % n]
        sum += a.x * b.y - b.x * a.y
    }
    return sum
}

/** The polygon clockwise on screen, with no two consecutive points the same. */
private fun clockwise(points: List<P>): List<P> {
    val out = ArrayList<P>(points.size)
    for (p in points) {
        val q = out.lastOrNull()
        if (q == null || hypot(p.x - q.x, p.y - q.y) > 1e-6) out.add(p)
    }
    while (out.size > 1 && hypot(out[0].x - out.last().x, out[0].y - out.last().y) <= 1e-6) {
        out.removeAt(out.size - 1)
    }
    if (area2(out) < 0.0) out.reverse()
    return out
}

/**
 * A filled outline stroked `width` wide with round joins: the outline grown by half the width,
 * each corner an arc. Meant for convex outlines (an eye); at a corner that turns the other way,
 * the two offset points are joined straight.
 */
internal fun grow(outline: List<P>, width: Double): List<P> {
    val points = clockwise(outline)
    val n = points.size
    val r = width / 2.0
    if (n < 3 || r <= 0.0) return points
    fun normal(a: P, b: P): P {
        val dx = b.x - a.x
        val dy = b.y - a.y
        val l = hypot(dx, dy)
        return P(dy / l, -dx / l)
    }
    val out = ArrayList<P>(n * 3)
    for (i in 0 until n) {
        val prev = points[(i + n - 1) % n]
        val c = points[i]
        val next = points[(i + 1) % n]
        val n0 = normal(prev, c)
        val n1 = normal(c, next)
        val a0 = atan2(n0.y, n0.x)
        var turn = atan2(n1.y, n1.x) - a0
        if (turn > PI) turn -= 2.0 * PI else if (turn <= -PI) turn += 2.0 * PI
        if (turn <= 0.0) {
            out.add(P(c.x + r * n0.x, c.y + r * n0.y))
            out.add(P(c.x + r * n1.x, c.y + r * n1.y))
            continue
        }
        val steps = maxOf(ceil(turn / (PI / 8.0)), 1.0).toInt()
        for (step in 0..steps) {
            val a = a0 + turn * step / steps
            out.add(P(c.x + r * cos(a), c.y + r * sin(a)))
        }
    }
    return out
}

/** What of `subject` lies where `a·x + b·y ≥ d`. */
private fun keep(subject: List<P>, a: Double, b: Double, d: Double): List<P> {
    val n = subject.size
    fun side(p: P) = a * p.x + b * p.y - d
    val out = ArrayList<P>(n + 4)
    for (i in 0 until n) {
        val p = subject[i]
        val q = subject[(i + 1) % n]
        val sp = side(p)
        val sq = side(q)
        if (sp >= 0.0) out.add(p)
        if ((sp >= 0.0) != (sq >= 0.0)) {
            val k = sp / (sp - sq)
            out.add(P(p.x + (q.x - p.x) * k, p.y + (q.y - p.y) * k))
        }
    }
    return out
}

/** What of `subject` lies where `lo ≤ (x + y) / 2 ≤ hi`: a band along the diagonal. */
internal fun band(subject: List<P>, lo: Double, hi: Double): List<P> {
    val out = keep(keep(subject, 1.0, 1.0, 2.0 * lo), -1.0, -1.0, -2.0 * hi)
    return if (out.size < 3) emptyList() else out
}

/** A circle as a polygon. */
internal fun circle(centre: P, radius: Double): List<P> = List(24) { i ->
    val a = 2.0 * PI * i / 24
    P(centre.x + radius * cos(a), centre.y + radius * sin(a))
}

/** Whether `p` is inside the closed polygon (even-odd). */
internal fun inside(p: P, polygon: List<P>): Boolean {
    val n = polygon.size
    var within = false
    for (i in 0 until n) {
        val a = polygon[i]
        val b = polygon[(i + n - 1) % n]
        if ((a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x) within = !within
    }
    return within
}

/** The signed distance from `p` to the closed outline (positive inside), and the nearest point on it. */
internal fun edgeDistance(outline: List<P>, p: P): Pair<Double, P> {
    val n = outline.size
    var best = Double.POSITIVE_INFINITY
    var near = p
    for (i in 0 until n) {
        val a = outline[(i + n - 1) % n]
        val b = outline[i]
        val dx = b.x - a.x
        val dy = b.y - a.y
        val l = dx * dx + dy * dy
        val t = if (l > 0.0) (((p.x - a.x) * dx + (p.y - a.y) * dy) / l).coerceIn(0.0, 1.0) else 0.0
        val q = P(a.x + t * dx, a.y + t * dy)
        val d = hypot(p.x - q.x, p.y - q.y)
        if (d < best) {
            best = d
            near = q
        }
    }
    return (if (inside(p, outline)) best else -best) to near
}

/** A glint fitted to an eye: its centre, its radius and the share of it shown. */
internal data class Fitted(val centre: P, val radius: Double, val shown: Double)

/**
 * A glint fitted to what the lids leave of an eye (`outline`), as the window's (`fit_glint`): from
 * `at`, its place on the round eye, it is pushed away from the nearest edge until it clears it by
 * `margin`; its radius is the room left there, never more than `r0`; and the share of it shown falls
 * to nothing as that room falls under a part of `r0`. Continuous in every input.
 */
internal fun fitGlint(outline: List<P>, at: P, r0: Double, margin: Double): Fitted {
    var c = at
    for (step in 0 until Glint.FIT_STEPS) {
        val (d, near) = edgeDistance(outline, c)
        val need = r0 + margin - d
        if (need <= 0.001) break
        val vx = c.x - near.x
        val vy = c.y - near.y
        val l = hypot(vx, vy).let { if (it == 0.0) 1.0 else it }
        val away = (if (d >= 0.0) 1.0 else -1.0) * need * Glint.FIT_PUSH / l
        c = P(c.x + vx * away, c.y + vy * away)
    }
    val room = edgeDistance(outline, c).first - margin
    val r = maxOf(minOf(room, r0), 0.0)
    val shown = if (r0 > 0.0) smoothstep((r / r0 - Glint.FIT_FADE_FROM) / Glint.FIT_FADE_BAND) else 0.0
    return Fitted(c, r, shown)
}
