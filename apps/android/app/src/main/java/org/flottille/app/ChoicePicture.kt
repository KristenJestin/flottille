package org.flottille.app

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.testTag
import androidx.compose.ui.unit.dp
import org.flottille.app.ui.Brands
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.LocalPalette

/** The side of the place of a picture in a choice, and of what is drawn in it: the window's. */
private val PLACE = 22.dp
private val MARK = 16.dp

/**
 * The picture of what a choice names, before its name: the one place that says it, as the window's
 * (`choice_picture.rs`). It is still, and a screen reader is told the name alone.
 */
internal object ChoicePicture {
    /** The picture of the project [name]. */
    fun project(name: String): @Composable () -> Unit = { Place("project:$name") { ProjectMark(name, MARK) } }

    /** The logo of the program [key], null for one that has none here. */
    fun brand(key: String): (@Composable () -> Unit)? {
        val mark = Brands.of(key) ?: return null
        return { Place("brand:$key") { Glyph(mark, LocalPalette.current.text, size = MARK) } }
    }
}

@Composable
private fun Place(of: String, content: @Composable () -> Unit) =
    Box(Modifier.size(PLACE).clearAndSetSemantics { testTag = of }, contentAlignment = Alignment.Center) { content() }
