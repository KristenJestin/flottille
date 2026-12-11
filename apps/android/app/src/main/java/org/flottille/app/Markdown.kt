package org.flottille.app

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.sp
import org.flottille.app.ui.Label
import org.flottille.app.ui.Type

/** A message's text, as the daemon sent it. */
@Composable
fun Markdown(source: String, modifier: Modifier = Modifier, onCopied: () -> Unit = {}) {
    Label(source, modifier, style = Type.Body.copy(lineHeight = 22.sp))
}
