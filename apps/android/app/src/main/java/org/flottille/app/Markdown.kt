package org.flottille.app

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalTextToolbar
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.commonmark.ext.gfm.strikethrough.Strikethrough
import org.flottille.core.FileLink
import org.commonmark.ext.gfm.strikethrough.StrikethroughExtension
import org.commonmark.ext.gfm.tables.TableBlock
import org.commonmark.ext.gfm.tables.TableCell
import org.commonmark.ext.gfm.tables.TableRow
import org.commonmark.ext.gfm.tables.TablesExtension
import org.commonmark.node.BlockQuote
import org.commonmark.node.BulletList
import org.commonmark.node.Code
import org.commonmark.node.Emphasis
import org.commonmark.node.FencedCodeBlock
import org.commonmark.node.HardLineBreak
import org.commonmark.node.Heading
import org.commonmark.node.HtmlBlock
import org.commonmark.node.HtmlInline
import org.commonmark.node.Image
import org.commonmark.node.IndentedCodeBlock
import org.commonmark.node.Link
import org.commonmark.node.ListItem
import org.commonmark.node.Node
import org.commonmark.node.OrderedList
import org.commonmark.node.Paragraph
import org.commonmark.node.SoftLineBreak
import org.commonmark.node.StrongEmphasis
import org.commonmark.node.Text
import org.commonmark.node.ThematicBreak
import org.commonmark.parser.Parser
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.FButton
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Palette
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type

/** What Copy puts on the clipboard, and the toast says: the window's word. */
const val COPIED = "Copied"

// CommonMark with GitHub's tables and strikethrough: what agents write and the window reads.
private val parser: Parser = Parser.builder()
    .extensions(listOf(TablesExtension.create(), StrikethroughExtension.create()))
    .build()

internal val Body = Type.Body.copy(lineHeight = 22.sp)
private val Mono = TextStyle(fontFamily = FontFamily.Monospace, fontSize = 13.sp, lineHeight = 19.sp)

/**
 * A message's text, as the daemon sent it (masked already), rendered as Markdown: nothing is read
 * or asked for to draw it. A message still arriving is parsed again as it grows; a fence still
 * open is code until it closes, as CommonMark reads it. Its text is a real selection (a long press),
 * whose menu offers Copy, Select all and, when [onQuote] is given, Quote: the passage selected, as
 * it is drawn, handed to [onQuote]; [offered] is what the message offers there of its own.
 * A link is handed to [onLink], never opened here: the page opens it as it opens a link card
 * (a page of the web in the browser, the machine's own through a tunnel, any other scheme not at all).
 * A path the machine said is a file of the session's place ([files]), in a line or a code span, is a
 * link too, handed to [onFile].
 */
@Composable
fun Markdown(
    source: String,
    modifier: Modifier = Modifier,
    onCopied: () -> Unit = {},
    onLink: (String) -> Unit = {},
    files: List<FileLink> = emptyList(),
    onFile: (FileLink) -> Unit = {},
    onQuote: ((String) -> Unit)? = null,
    offered: MenuEntry? = null,
) {
    val palette = LocalPalette.current
    val document = remember(source) { parser.parse(source) }
    Selectable(modifier, onCopied, onQuote, offered) {
        MarkdownBlocks(document, palette.text, Actions(onCopied, onLink, files, onFile), 0)
    }
}

/** Markdown held whole under a finger, with no selection of its own: a passage of a document, drawn as a message is. */
@Composable
internal fun MarkdownPassage(source: String, onCopied: () -> Unit, onLink: (String) -> Unit) {
    val ink = LocalPalette.current.text
    val document = remember(source) { parser.parse(source) }
    Column(verticalArrangement = Arrangement.spacedBy(Space.Sm)) { MarkdownBlocks(document, ink, Actions(onCopied, onLink), 0) }
}

/**
 * A part of a long table: it [goesOn] from the one before, or [more] follow it. [widest] is the rows that
 * make the whole's columns as wide as they are, so that each part's are, and [scroll] moves them together.
 */
internal class TablePart(val goesOn: Boolean, val more: Boolean, val widest: String, val scroll: ScrollState)

@Composable
internal fun MarkdownTable(source: String, part: TablePart, onCopied: () -> Unit, onLink: (String) -> Unit) {
    val table = remember(source) { parser.parse(source).firstChild as? TableBlock } ?: return
    Table(table, LocalPalette.current.text, Actions(onCopied, onLink), part)
}

/** The words of [source], without its marks. */
internal fun wordsOf(source: String): String = plainText(parser.parse(source))

/** A message's text, whatever draws it: a real selection, whose menu [Markdown] says. */
@Composable
internal fun Selectable(
    modifier: Modifier = Modifier,
    onCopied: () -> Unit = {},
    onQuote: ((String) -> Unit)? = null,
    offered: MenuEntry? = null,
    content: @Composable () -> Unit,
) {
    val view = LocalView.current
    val presenter = LocalMenuPresenter.current
    val system = LocalClipboardManager.current
    val copied by rememberUpdatedState(onCopied)
    val quote by rememberUpdatedState(onQuote)
    val offers by rememberUpdatedState(offered)
    val quoting = onQuote != null
    val clipboard = remember(system) { QuotingClipboard(system) }
    val toolbar = remember(view, presenter, clipboard, quoting) {
        SelectionToolbar(view, presenter, clipboard, { copied() }, if (quoting) ({ passage -> quote?.invoke(passage) }) else null) { offers }
    }
    CompositionLocalProvider(LocalTextToolbar provides toolbar, LocalClipboardManager provides clipboard) {
        SelectionContainer(modifier) {
            Column(
                Modifier.animateContentSize(Motion.spec(Motion.ENTER)),
                verticalArrangement = Arrangement.spacedBy(Space.Sm),
            ) { content() }
        }
    }
}

private fun Node.children(): List<Node> = generateSequence(firstChild) { it.next }.toList()

@Composable
private fun MarkdownBlocks(parent: Node, ink: Color, actions: Actions, depth: Int) {
    for (node in parent.children()) MarkdownBlock(node, ink, actions, depth)
}

@Composable
private fun MarkdownBlock(node: Node, ink: Color, actions: Actions, depth: Int) {
    val palette = LocalPalette.current
    val onCopied = actions.onCopied
    // Quotes and lists nest only so deep: deeper, their words are text, so that no message can
    // nest the page's drawing past what a phone's stack holds.
    if (depth >= MAX_DEPTH && (node is BlockQuote || node is BulletList || node is OrderedList)) {
        BasicText(plainText(node), style = Body.copy(color = ink))
        return
    }
    when (node) {
        is Paragraph -> {
            val only = node.firstChild
            if (only is Image && only.next == null) {
                // The window draws a picture; the phone shows its source, labelled.
                SourceBlock("Picture", null, imageSource(only), "drawn:picture", onCopied)
            } else {
                BasicText(inlines(node, palette, actions), style = Body.copy(color = ink))
            }
        }
        is Heading -> BasicText(inlines(node, palette, actions), style = titleStyle(node.level).copy(color = ink))
        is BulletList -> ListBlock(node.children().map { "•" to it }, ink, actions, depth + 1)
        is OrderedList -> {
            val start = node.markerStartNumber ?: 1
            val delimiter = node.markerDelimiter ?: "."
            ListBlock(node.children().mapIndexed { i, item -> "${start + i}$delimiter" to item }, ink, actions, depth + 1)
        }
        is BlockQuote -> {
            val bar = palette.line2
            Column(
                Modifier
                    .fillMaxWidth()
                    .drawBehind { drawRect(bar, Offset.Zero, Size(3.dp.toPx(), size.height)) }
                    .padding(start = Space.Md),
                verticalArrangement = Arrangement.spacedBy(Space.Xs),
            ) { MarkdownBlocks(node, palette.mute, actions, depth + 1) }
        }
        is FencedCodeBlock -> {
            val code = node.literal.orEmpty().removeSuffix("\n")
            when (val language = node.info.orEmpty().trim().substringBefore(' ').lowercase()) {
                "mermaid" -> SourceBlock("Diagram", "mermaid", code, "drawn:mermaid", onCopied)
                "chart" -> SourceBlock("Chart", "chart", code, "drawn:chart", onCopied)
                else -> SourceBlock(language.ifEmpty { "Code" }, null, code, "code", onCopied)
            }
        }
        is IndentedCodeBlock -> SourceBlock("Code", null, node.literal.orEmpty().removeSuffix("\n"), "code", onCopied)
        is HtmlBlock -> BasicText(node.literal.orEmpty().trimEnd(), style = Body.copy(color = ink))
        is ThematicBreak -> Box(Modifier.fillMaxWidth().height(1.dp).background(palette.line))
        is TableBlock -> Table(node, ink, actions)
        else -> MarkdownBlocks(node, ink, actions, depth)
    }
}

internal fun titleStyle(level: Int): TextStyle = when (level) {
    1 -> TextStyle(fontSize = 20.sp, lineHeight = 28.sp, fontWeight = FontWeight.SemiBold)
    2 -> TextStyle(fontSize = 18.sp, lineHeight = 26.sp, fontWeight = FontWeight.SemiBold)
    else -> TextStyle(fontSize = 16.sp, lineHeight = 24.sp, fontWeight = FontWeight.SemiBold)
}

/** A list: each item its mark, then its blocks (a nested list among them). */
@Composable
private fun ListBlock(items: List<Pair<String, Node>>, ink: Color, actions: Actions, depth: Int) {
    val palette = LocalPalette.current
    Column(verticalArrangement = Arrangement.spacedBy(Space.Xs)) {
        for ((mark, item) in items) {
            Row(Modifier.fillMaxWidth()) {
                BasicText(mark, Modifier.widthIn(min = 20.dp).padding(end = Space.Xs), style = Body.copy(color = palette.mute))
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.Xs)) {
                    if (item is ListItem) MarkdownBlocks(item, ink, actions, depth) else MarkdownBlock(item, ink, actions, depth)
                }
            }
        }
    }
}

/**
 * A block of source: code, or what the window draws (a diagram, a chart, a picture) shown as its
 * text, labelled with its kind. Monospace, never wrapped (it scrolls sideways), with Copy.
 */
@Composable
private fun SourceBlock(label: String, meta: String?, code: String, tag: String, onCopied: () -> Unit) {
    val palette = LocalPalette.current
    val clipboard = LocalClipboardManager.current
    val shape = RoundedCornerShape(8.dp)
    Column(
        Modifier
            .fillMaxWidth()
            .background(palette.card, shape)
            .border(1.dp, palette.line, shape)
            .testTag(tag),
    ) {
        Row(Modifier.fillMaxWidth().padding(start = Space.Md), verticalAlignment = Alignment.CenterVertically) {
            Label(label, style = Type.Small.copy(fontWeight = FontWeight.Medium), color = palette.mute)
            if (meta != null) Label(" · $meta", style = Type.Small, color = palette.faint)
            Spacer(Modifier.weight(1f))
            FButton(
                "Copy",
                {
                    clipboard.setText(AnnotatedString(code))
                    onCopied()
                },
                kind = ButtonKind.Ghost,
            )
        }
        Box(
            Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .testTag("code-scroll")
                .padding(start = Space.Md, end = Space.Md, bottom = Space.Md),
        ) {
            BasicText(code, Modifier.testTag("code-text"), style = Mono.copy(color = palette.text), softWrap = false)
        }
    }
}

/** A table: its columns as wide as their widest cell, each cell one line; it scrolls sideways. */
@Composable
private fun Table(table: TableBlock, ink: Color, actions: Actions, part: TablePart? = null) {
    val palette = LocalPalette.current
    val all = rowsOf(table)
    // Its head is on its first part.
    val rows = if (part?.goesOn == true) all.drop(1) else all
    val widest = remember(part?.widest) { part?.let { (parser.parse(it.widest).firstChild as? TableBlock)?.let(::rowsOf) }.orEmpty() }
    val columns = rows.maxOfOrNull { it.size } ?: 0
    val shape = RoundedCornerShape(8.dp)
    Box(Modifier.fillMaxWidth().horizontalScroll(part?.scroll ?: rememberScrollState()).testTag("table")) {
        Row(if (part == null) Modifier.border(1.dp, palette.line, shape) else Modifier.partOfFrame(palette.line, part)) {
            for (column in 0 until columns) {
                Column(Modifier.width(IntrinsicSize.Max)) {
                    widest.forEach { row -> row.getOrNull(column)?.let { Measured(it, ink, actions) } }
                    rows.forEachIndexed { index, row ->
                        val cell = row.getOrNull(column)
                        val header = cell?.isHeader == true
                        val line = palette.line
                        val last = index == rows.lastIndex && part?.more != true
                        Box(
                            Modifier
                                .fillMaxWidth()
                                .background(if (header) palette.card2 else palette.card2.copy(alpha = 0f))
                                .drawBehind {
                                    if (!last) drawRect(line, Offset(0f, size.height - 1.dp.toPx()), Size(size.width, 1.dp.toPx()))
                                }
                                .padding(horizontal = Space.Md, vertical = Space.Sm),
                            contentAlignment = when (cell?.alignment) {
                                TableCell.Alignment.CENTER -> Alignment.Center
                                TableCell.Alignment.RIGHT -> Alignment.CenterEnd
                                else -> Alignment.CenterStart
                            },
                        ) {
                            BasicText(cell?.let { inlines(it, palette, actions) } ?: AnnotatedString(""), style = cellStyle(ink, header), softWrap = false, maxLines = 1)
                        }
                    }
                }
            }
        }
    }
}

private fun rowsOf(table: TableBlock): List<List<TableCell>> =
    table.children().flatMap { it.children() }.filterIsInstance<TableRow>().map { row -> row.children().filterIsInstance<TableCell>() }

private fun cellStyle(ink: Color, header: Boolean): TextStyle = Body.copy(color = ink, fontWeight = if (header) FontWeight.SemiBold else FontWeight.Normal)

/** A cell of another part, which takes its width alone: neither drawn nor said. */
@Composable
private fun Measured(cell: TableCell, ink: Color, actions: Actions) {
    BasicText(
        inlines(cell, LocalPalette.current, actions),
        Modifier
            .clearAndSetSemantics {}
            .layout { measurable, _ ->
                val placeable = measurable.measure(Constraints())
                layout(placeable.width, 0) {}
            }
            .padding(horizontal = Space.Md),
        style = cellStyle(ink, cell.isHeader),
        softWrap = false,
        maxLines = 1,
    )
}

/** The frame of a table, open where another part of it touches this one. */
private fun Modifier.partOfFrame(line: Color, part: TablePart): Modifier = drawWithContent {
    drawContent()
    val wide = 1.dp.toPx()
    val round = 8.dp.toPx()
    val above = if (part.goesOn) 2 * round else 0f
    val below = if (part.more) 2 * round else 0f
    clipRect {
        drawRoundRect(
            line,
            Offset(wide / 2, wide / 2 - above),
            Size(size.width - wide, size.height - wide + above + below),
            CornerRadius(round),
            Stroke(wide),
        )
    }
}

/** The inline content of [node]: its emphasis, code and links as styles, no mark of Markdown left. */
private fun inlines(node: Node, palette: Palette, actions: Actions): AnnotatedString =
    buildAnnotatedString { inline(node, palette, actions) }

private fun AnnotatedString.Builder.inline(node: Node, palette: Palette, actions: Actions) {
    val code = SpanStyle(fontFamily = FontFamily.Monospace, fontSize = 13.sp, background = palette.card2)
    for (child in node.children()) {
        when (child) {
            is Text -> withFiles(child.literal, palette, actions) { append(it) }
            is Code -> {
                val file = actions.files.firstOrNull { it.src == child.literal.trim() }
                if (file == null) {
                    withStyle(code) { append(child.literal) }
                } else {
                    fileLink(file, palette, actions) { withStyle(code) { append(child.literal) } }
                }
            }
            is Emphasis -> withStyle(SpanStyle(fontStyle = FontStyle.Italic)) { inline(child, palette, actions) }
            is StrongEmphasis -> withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { inline(child, palette, actions) }
            is Strikethrough -> withStyle(SpanStyle(textDecoration = TextDecoration.LineThrough)) { inline(child, palette, actions) }
            // Handed to the page, never to Compose's own handler, which would open any scheme.
            is Link -> {
                val url = child.destination.orEmpty()
                // A link to a path its machine said is that file's link, opened or saying why not.
                val file = actions.files.firstOrNull { it.src == url.trim() }
                if (file != null) {
                    fileLink(file, palette, actions) { inline(child, palette, actions) }
                    continue
                }
                withLink(
                    LinkAnnotation.Url(
                        url,
                        TextLinkStyles(SpanStyle(color = palette.run, textDecoration = TextDecoration.Underline)),
                    ) { actions.onLink(url) },
                ) { inline(child, palette, actions) }
            }
            is Image -> withStyle(code) { append(imageSource(child)) }
            is SoftLineBreak, is HardLineBreak -> append("\n")
            is HtmlInline -> append(child.literal)
            else -> inline(child, palette, actions)
        }
    }
}

/** [text], the paths of [Actions.files] it writes made links, the rest given to [plain]. */
private fun AnnotatedString.Builder.withFiles(text: String, palette: Palette, actions: Actions, plain: AnnotatedString.Builder.(String) -> Unit) {
    var at = 0
    while (at < text.length) {
        val found = actions.files
            .mapNotNull { file -> text.indexOf(file.src, at).takeIf { it >= 0 }?.let { it to file } }
            .minByOrNull { it.first }
        if (found == null) {
            plain(text.substring(at))
            return
        }
        val (start, file) = found
        plain(text.substring(at, start))
        fileLink(file, palette, actions) { append(file.src) }
        at = start + file.src.length
    }
}

/** A path of the message as a link: a tap hands it to the page, which opens the copy its machine sends. */
private fun AnnotatedString.Builder.fileLink(file: FileLink, palette: Palette, actions: Actions, content: AnnotatedString.Builder.() -> Unit) {
    withLink(
        LinkAnnotation.Clickable(
            "file:${file.shown}:${file.src}",
            TextLinkStyles(SpanStyle(color = palette.run, textDecoration = TextDecoration.Underline)),
        ) { actions.onFile(file) },
    ) { content() }
}

/** What a message's blocks hand back: a copy made, a link or a path tapped. */
private class Actions(
    val onCopied: () -> Unit,
    val onLink: (String) -> Unit,
    val files: List<FileLink> = emptyList(),
    val onFile: (FileLink) -> Unit = {},
)

/** How deep quotes and lists nest before their words are drawn as text. */
private const val MAX_DEPTH = 6

/** The words of [node] and all it holds, a line for each paragraph, walked without recursion. */
private fun plainText(node: Node): String {
    val out = StringBuilder()
    val stack = ArrayDeque<Node>().apply { addLast(node) }
    while (stack.isNotEmpty()) {
        val next = stack.removeLast()
        when (next) {
            is Text -> out.append(next.literal)
            is Code -> out.append(next.literal)
            is FencedCodeBlock -> out.append(next.literal)
            is IndentedCodeBlock -> out.append(next.literal)
            is SoftLineBreak, is HardLineBreak -> out.append('\n')
            is Paragraph, is Heading -> if (out.isNotEmpty() && !out.endsWith("\n")) out.append('\n')
            else -> Unit
        }
        var child = next.lastChild
        while (child != null) {
            stack.addLast(child)
            child = child.previous
        }
    }
    return out.toString().trim()
}

/** A picture's Markdown, as it was written. */
private fun imageSource(image: Image): String {
    val alt = image.children().joinToString("") { (it as? Text)?.literal.orEmpty() }
    return "![$alt](${image.destination})"
}
