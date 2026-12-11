package org.flottille.app

import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasAnyDescendant
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.font.FontFamily
import org.flottille.app.ui.FlottilleTheme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * A message rendered as Markdown (#1794), with invented messages: one test for each scenario of the
 * issue, named after it. The session page's own (the page renders it, a long press copies it) are
 * in `SessionPageTest`.
 */
// Native graphics: text is measured as on a phone (the legacy shadows give each glyph one pixel), so
// that a long line is wider than the screen.
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-night-xhdpi", application = android.app.Application::class)
class MarkdownTest {
    @get:Rule
    val rule = createComposeRule()

    private lateinit var context: Context
    private var copied = 0

    private fun show(source: () -> String) {
        rule.setContent {
            context = LocalContext.current
            FlottilleTheme(dark = true) { Markdown(source(), Modifier.testTag("message"), onCopied = { copied++ }) }
        }
        rule.waitForIdle()
    }

    private fun layout(node: SemanticsNodeInteraction): TextLayoutResult {
        val out = mutableListOf<TextLayoutResult>()
        node.fetchSemanticsNode().config[SemanticsActions.GetTextLayoutResult].action!!.invoke(out)
        return out.first()
    }

    /** How far the node tagged [tag] scrolls sideways, and where it is. */
    private fun sideways(tag: String) = rule.onNodeWithTag(tag).fetchSemanticsNode().config[SemanticsProperties.HorizontalScrollAxisRange]

    private fun clipboard(): String? =
        context.getSystemService(ClipboardManager::class.java).primaryClip?.getItemAt(0)?.text?.toString()

    @Test
    fun a_fenced_code_block_is_monospace_and_scrolls_sideways() {
        val line = "let total = compute(first_argument, second_argument, third_argument, fourth_argument, fifth_argument);"
        show { "Run this:\n\n```rust\n$line\n```\n" }

        val code = rule.onNodeWithTag("code-text")
        code.assert(hasText(line))
        assertEquals(FontFamily.Monospace, layout(code).layoutInput.style.fontFamily)
        // One line, never wrapped: it scrolls instead.
        assertEquals(1, layout(code).lineCount)
        assertTrue("the line is wider than the phone", sideways("code-scroll").maxValue() > 0f)
        rule.onNodeWithTag("code-scroll").performTouchInput { swipeLeft() }
        rule.waitForIdle()
        assertTrue("it scrolled sideways", sideways("code-scroll").value() > 0f)
        // Labelled with its language, and no fence shown.
        rule.onNode(hasTestTag("code") and hasAnyDescendant(hasText("rust"))).assertExists()
        rule.onAllNodes(hasText("```", substring = true)).assertCountEquals(0)

        // Its Copy puts the code, alone, on the clipboard.
        rule.onNode(hasText("Copy") and hasAnyAncestor(hasTestTag("code"))).performClick()
        rule.waitForIdle()
        assertEquals(line, clipboard())
        assertEquals(1, copied)
    }

    @Test
    fun a_link_opens_with_the_system_s_handler() {
        show { "Read [the guide](https://example.org/guide) first." }

        val text = "Read the guide first."
        val node = rule.onNodeWithText(text)
        val box = layout(node).getBoundingBox(text.indexOf("guide"))
        node.performTouchInput { click(box.center) }
        rule.waitForIdle()

        val started = shadowOf(RuntimeEnvironment.getApplication()).nextStartedActivity
        assertEquals(Intent.ACTION_VIEW, started?.action)
        assertEquals("https://example.org/guide", started?.dataString)
    }

    @Test
    fun a_table_is_rendered_and_scrolls() {
        show {
            """
            | Check | Result | Notes |
            |---|---|---|
            | build | passes | a rather long note that makes the table wider than a narrow phone |
            | lint | fails | another note, long enough to need the room |
            """.trimIndent()
        }

        rule.onNode(hasText("Check") and hasAnyAncestor(hasTestTag("table"))).assertExists()
        rule.onNode(hasText("fails") and hasAnyAncestor(hasTestTag("table"))).assertExists()
        rule.onAllNodes(hasText("|", substring = true)).assertCountEquals(0)
        assertTrue("the table is wider than the phone", sideways("table").maxValue() > 0f)
        rule.onNodeWithTag("table").performTouchInput { swipeLeft() }
        rule.waitForIdle()
        assertTrue("it scrolled sideways", sideways("table").value() > 0f)
    }

    @Test
    fun a_mermaid_or_chart_block_shows_its_source_labelled_with_its_kind() {
        show {
            """
            The flow:

            ```mermaid
            graph TD
              Start --> Done
            ```

            The numbers:

            ```chart
            {"type": "bar", "data": [1, 2]}
            ```

            ![A sketch of the flow](sketch.png)
            """.trimIndent()
        }

        val diagram = rule.onNodeWithTag("drawn:mermaid")
        diagram.assert(hasAnyDescendant(hasText("Diagram")))
        diagram.assert(hasAnyDescendant(hasText("graph TD\n  Start --> Done")))
        val chart = rule.onNodeWithTag("drawn:chart")
        chart.assert(hasAnyDescendant(hasText("Chart")))
        chart.assert(hasAnyDescendant(hasText("{\"type\": \"bar\", \"data\": [1, 2]}")))
        val picture = rule.onNodeWithTag("drawn:picture")
        picture.assert(hasAnyDescendant(hasText("Picture")))
        picture.assert(hasAnyDescendant(hasText("![A sketch of the flow](sketch.png)")))
        // Nothing else is lost.
        rule.onNodeWithText("The flow:").assertExists()
        rule.onNodeWithText("The numbers:").assertExists()
    }

    @Test
    fun a_message_streaming_with_an_open_fence_renders_it_as_code_then_closes_it() {
        var source by mutableStateOf("Here is the fix:\n\n```kotlin\nfun main() {\n    println(")
        show { source }

        // The fence is open: what follows it is code already, and no fence is shown.
        rule.onNodeWithTag("code-text").assert(hasText("fun main() {\n    println("))
        rule.onAllNodes(hasText("```", substring = true)).assertCountEquals(0)
        val top = rule.onNodeWithTag("code").fetchSemanticsNode().positionInRoot

        // The rest arrives: the fence closes, and what comes after it is text again.
        source += "\"hi\")\n}\n```\n\nThat is all."
        rule.waitForIdle()
        rule.onNodeWithTag("code-text").assert(hasText("fun main() {\n    println(\"hi\")\n}"))
        rule.onAllNodesWithTag("code").assertCountEquals(1)
        rule.onNode(hasText("That is all.") and !hasAnyAncestor(hasTestTag("code"))).assertExists()
        // The block did not move as it grew.
        assertEquals(top, rule.onNodeWithTag("code").fetchSemanticsNode().positionInRoot)
    }
}
