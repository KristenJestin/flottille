package org.flottille.core

import org.flottille.core.ffi.FaceSurprise as Surprise
import org.flottille.core.ffi.faceFamilies as faceFamiliesIn
import org.flottille.core.ffi.faceKeeps as faceKeepsIn
import org.flottille.core.ffi.faceNothingLeft as faceNothingLeftIn
import org.flottille.core.ffi.faceOptions as faceOptionsIn

/** A family of a face (`top`, `head`…), its [title], and what the face has of it in words ([value], empty for nothing it can name). */
data class FaceFamily(val key: String, val title: String, val value: String)

/**
 * An option of a family: whether the face has it, whether the bot's role suggests it (a hat, which comes
 * first), the look that choosing it [gives], and the one it is [drawn] as in its grid.
 */
data class FaceOption(val name: String, val label: String, val chosen: Boolean, val suggested: Boolean, val gives: FaceLook, val drawn: FaceLook)

/** Choosing a bot's face (`docs/bots.md`, "Choosing a face"), by the rules and the words of the window. */
object FaceChoice {
    /** The families in the order of the form, each with what [look] has of it. */
    fun families(look: FaceLook): List<FaceFamily> =
        faceFamiliesIn(FaceLife.crossing(look)).map { FaceFamily(it.key, it.title, it.value) }

    /** The options of the family [key] for [look], in the order they are drawn, the hat that [role] suggests first. */
    fun options(key: String, look: FaceLook, role: String): List<FaceOption> =
        faceOptionsIn(key, FaceLife.crossing(look), role).map {
            FaceOption(it.name, it.label, it.chosen, it.suggested, FaceLife.look(it.gives), FaceLife.look(it.drawn))
        }

    /** What "Surprise me" keeps, in words. */
    fun keeps(locked: Set<String>): String = faceKeepsIn(locked.toList())

    /** What is said when a surprise has nothing new to give. */
    val nothingLeft: String get() = faceNothingLeftIn()
}

/** "Surprise me", for one bot whose face is being chosen: it never gives a look twice. */
class FaceSurprise {
    private val surprise = Surprise()

    /** Another look than [look], with the families [locked] and the mouth kept, unlike each of [others]; null when nothing new is left. */
    fun next(look: FaceLook, locked: Set<String>, others: List<FaceLook>, role: String): FaceLook? =
        surprise.next(FaceLife.crossing(look), locked.toList(), others.map(FaceLife::crossing), role)?.let(FaceLife::look)
}
